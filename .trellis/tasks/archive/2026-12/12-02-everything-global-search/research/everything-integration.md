# Research: Integrating voidtools Everything for This PC Search

## 1. Current Arke This PC (`Scope::Computer`) Architecture

- **UI Scope & Panel (`crates/app/src/explorer_scope.rs`)**:
  - `Scope::Computer` (`explorer_scope.rs:158-162`) routes searches through `Explorer::run_global` (`explorer_scope.rs:564-600`).
  - `computer_placeholder` (`explorer_scope.rs:669-703`) checks `Self::computer_enabled(cx)` (`explorer_scope.rs:623-625`), which currently returns `GlobalSearch::global(cx).is_some_and(|g| g.read(cx).enabled())` (`settings.global_search`).
  - When disabled, `computer_off_state` (`explorer_scope.rs:705-755`) displays `scope.computer_off` (`尚未开启整台电脑搜索` in `crates/app/locales/app.yml:408`) and an `开启` button (`scope-enable-index`) that flips `settings.global_search = true`.
  - When enabled, `Explorer::run_global` strips `content:` (`iq::without_content(&self.query)`), calls `GlobalSearch::search`, wraps `Found` via `to_results` (`explorer_scope.rs:186-222`) into `SearchResults` with `root: PathBuf::new()` and full path in `SearchHit.rel`, then applies `without_gone`, `arrange_results`, and `show_search_results`.
  - `Explorer::computer_info` (`explorer_scope.rs:628-654`) displays match counts (`MAX_COMPUTER_HITS = 1_000`) and `index_status_text(cx)` (`explorer_scope.rs:1177-1209`).
  - `index_controls` (`explorer_scope.rs:1230-1293`) renders the lightning button (install/uninstall `arke-indexd`) and refresh button (rebuild index).
  - `Explorer::contents_unavailable` (`crates/app/src/explorer_filters.rs:311-319`) blocks `content:` toggles in `Scope::Computer` with `filter.contents_unavailable` (`整台电脑无法使用：索引只有文件名`).

- **Global Search Engine (`crates/app/src/global_search.rs`)**:
  - `GlobalSearch` (`global_search.rs:113-137`) manages local `IndexService` (`arke_core::index_service::IndexService`), optional `arke_indexd::client::ServiceJournal`, and per-share `NetIndex` instances.
  - `GlobalSearch::search` (`global_search.rs:544-607`) returns `Option<Task<Found>>`, running exact (`NameMatch::Exact`) and optional fuzzy (`NameMatch::Similar`) passes, adding `frecent_hits`, and merging via `arke_core::rank::merge`.
  - `GlobalSearch::local_service` (`global_search.rs:537-539`) is also used by folder size lookups (separate from search query execution, only answers for volumes followed live by `IndexService`).

- **Query Parsing & Ranking (`crates/core/src/index_query.rs`, `crates/core/src/rank.rs`)**:
  - `iq::Query` parses `ext:`, `*.ext`, `size:`, `dm:`, `file:`, `folder:`, `type:`, `content:`, and name tokens (with `folder\name` support and `'exact` marker).
  - `arke_core::rank::rerank` / `merge` ranks `IndexHit`s by `MatchClass` (`Exact > Prefix > Contains > Fuzzy`), score + `frecency_bonus` + `path_bonus`, and shorter path tie-break.
  - `IndexHit` (`crates/core/src/index.rs:364-376`) contains `path`, `is_dir`, `size`, `modified`, `highlights: Vec<Range<usize>>`, and `score`.

- **Settings (`crates/app/src/settings.rs`, `crates/app/src/workspace_settings.rs`)**:
  - `Settings::global_search` (`settings.rs:596`) defaults to `false`.
  - `workspace_settings.rs:4426-4479` renders Settings > Search, dimming index/ranking/scope/network sections when `global_search` is false via `needs(on, section)`.
  - Per `.trellis/spec/arke-app/backend/settings-json.md`, `Settings` derives `Deserialize` with `#[serde(default)]`, and any new enum requires `#[serde(other)]` on its last unit variant.
- **Folders Arke never indexes (`crates/core/src/index.rs`)**: `SKIP_DIRS` (`$recycle.bin`, `system volume information`, `$windows.~bt`, ...; `is_skipped_dir`, `index.rs:77`) are never entered regardless of settings; `BUILD_DIRS` (`node_modules`, `.git`, ...; `is_named_build_dir`, `:141`) only with `search_skip_build_dirs`, and `is_build_dir` (`:127`) additionally needs the sibling names in the parent. Everything indexes all of these, so the Everything post-pass has to apply them.
- **Visibility gaps in `arke-core`**: `IndexHit::new` is `pub(crate)` (`index.rs:385`) with a private `score`; `PathMatcher` is `pub(crate)` (`:406`). `arke-app` needs public forms of both for the Everything path. `arke_core::rank::frecent_hits` (`rank.rs:231`) is public and works without `IndexService`; `arke_core::time::{system_time_from_filetime, filetime_from_system_time}` (`time.rs:48`, `:65`) are public, `civil_from_days` is not.
- **Folder sizes**: `GlobalSearch::local_service` (`global_search.rs:537`) feeds `explorer_sizes.rs:517` and `properties.rs:450`; it is `None` whenever the local `IndexService` isn't running.
- **Explorer triggers**: `watch_global` (`explorer_scope.rs:604-621`) re-queries only when `GlobalSearch::total_count()` changes, and `index_incomplete` (`:1169`) is `enabled() && status.count.is_none()`; both need Everything-aware handling (design §4.1/§4.2).

## 2. How voidtools Everything Works on Windows

- **Service vs IPC Client Architecture**:
  - Everything's Windows service (`Everything` / `Everything (1.5a)`, launched with `-svc`) is an elevated NTFS MFT / USN journal helper for the Everything process; **Everything 1.4's Windows service does NOT build a queryable database or expose query IPC on its own**.
  - External applications query the **running Everything client / background tray / client-service instance** via IPC:
    1. **WM_COPYDATA IPC v2 (`everything_ipc.h`)**: supported by both Everything 1.4 and Everything 1.5 (including 1.5a named instance).
       - Target window class: `"EVERYTHING_TASKBAR_NOTIFICATION"` (default/unnamed instance, including Everything 1.4 and Everything 1.5 with `NO_ALPHA_INSTANCE`) or `"EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)"` (Everything 1.5 alpha default named instance).
       - Uses `FindWindowW` + a hidden message-only reply window (`HWND_MESSAGE`) + `SendMessageW` / `SendMessageTimeoutW` with `WM_COPYDATA` (`EVERYTHING_IPC_COPYDATA_QUERY2W`), receiving `EVERYTHING_IPC_LIST2` + `EVERYTHING_IPC_ITEM2` items with full path, filename, size, date modified, and attributes (file vs folder).
       - Requires no external `Everything64.dll` or `es.exe` dependency; Arke already has `Win32_System_DataExchange` and `Win32_UI_WindowsAndMessaging` enabled in `crates/app/Cargo.toml`.
       - Note on UIPI: UIPI blocks sends from lower to higher integrity. If Everything runs elevated and Arke runs unelevated, it is Arke's **query** (`SendMessageTimeoutW` to Everything's window) that is blocked; the reply direction (elevated → unelevated) is never blocked, so `ChangeWindowMessageFilterEx` on the reply window doesn't change that case. A window that exists but can't be messaged → treat as IPC failure and fall back. Only an Everything client running with the Everything service (the normal setup) is reachable.
    2. **Windows SCM detection (`OpenSCManagerW` / `OpenServiceW`) & `-startup`**:
       - Service names: `"Everything"` (Everything 1.4) and `"Everything (1.5a)"` (Everything 1.5 alpha).
       - Note on Everything 1.5 named instance: if `"Everything (1.5a)"` is installed/running, its client/tray uses `-instance "1.5a"` (or `Everything64.exe`/`Everything.exe` default behavior when 1.5a is installed) and exposes window class `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)` (unless `NO_ALPHA_INSTANCE` is configured).
       - Launching `<exe_from_service_image_path> -startup` starts Everything silently into the system tray without showing the main Everything window, loading/updating its database and exposing its IPC window without UAC (provided the Everything service is running).
    3. **Everything 1.5 Client Service / SDK3 Named Pipes**:
       - Everything 1.5 also supports named pipes / `Everything3_x64.dll` (and `-install-client-service`), though `WM_COPYDATA` IPC2 works out of the box with both 1.4 and 1.5a desktop/tray instances without bundling third-party binaries or GPL/LGPL SDK DLLs.

### 2.4 Verified against voidtools' documentation (2026-12-02)

- Search functions take `<=`, `<`, `>`, `>=`, `=` (with granularity) and ranges written `start..end` (also `start...end`, `start-end`). Documented forms: `size:10mb..50mb`, `dm:2025-07-01..2026-06-30`, `!e:` (exclude a drive), `"c:\program files\"` (quoted, trailing backslash = that folder), `folder:`, `ext:cpp;h;cs`. Sources: voidtools.com/support/everything/searching/ and forum thread t=10176.
- `dm:` accepts ISO8601 `YYYY-MM-DDThh:mm:ss` (local time). **Correction (live check 2026-12-02, Everything 1.4.1.1015): raw FILETIME-number bounds, which forum t=10176 describes, do not filter** — `dm:132539424000000000..133000000000000000` returned 0 items while `dm:2021-01-01..2022-06-18` returned 22468 on the same index. Arke's `[lo, hi)` Unix bounds therefore go out as local ISO dates (`+ Clock::utc_offset`), not FILETIME ticks.
- IPC sort types: `EVERYTHING_IPC_SORT_NAME_ASCENDING = 1`, `EVERYTHING_IPC_SORT_DATE_MODIFIED_DESCENDING = 14` (forum t=6060). `EVERYTHING_IPC_LIST2` = `totitems, numitems, offset, request_flags, sort_type`, then `numitems` × `EVERYTHING_IPC_ITEM2`; `ITEM2` = `DWORD flags; DWORD data_offset`, with the requested fields laid out after it in request-flag bit order (forum t=5724). The reply arrives as `WM_COPYDATA` with `dwData == reply_copydata_message` (as `es.exe` and the Windhawk Everything mod do).
- Everything 1.5 alpha runs as instance `1.5a`; SDK3 named pipes are out of scope (forum t=15853).

### 2.5 Constants to confirm from the official `everything_ipc.h` (verified 2026-12-02)

Source: `Everything-SDK.zip` downloaded from voidtools.com on 2026-12-02, file `ipc/everything_ipc.h` (SDK covers Everything 1.4 and 1.5; no separate version string in the header). All structs below are inside `#pragma pack (push,1)` … `#pragma pack (pop)` (lines 729–846), i.e. 1-byte packed: item payloads (`LARGE_INTEGER` size, `FILETIME`) can sit at unaligned offsets and must be read as unaligned little-endian.

| Item | Value | Status |
|---|---|---|
| Window class, unnamed instance (1.4 / 1.5) | `EVERYTHING_TASKBAR_NOTIFICATION` (`EVERYTHING_IPC_WNDCLASSW`, :411) | verified |
| Window class, named instance | `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)` (1.5a convention, not in 1.4-era SDK header) | per design |
| `EVERYTHING_WM_IPC` | `WM_USER` (0x0400), :12 | verified |
| `EVERYTHING_IPC_IS_DB_LOADED` | `401`, :73 | verified |
| `EVERYTHING_IPC_COPYDATA_QUERY2W` | `18`, :676 | verified |
| Request flags `_FULL_PATH_AND_NAME` / `_SIZE` / `_DATE_MODIFIED` / `_ATTRIBUTES` | `0x4` / `0x10` / `0x40` / `0x100`, :707–:713 | verified |
| `EVERYTHING_IPC_FOLDER` (item flag) | `0x1` (`EVERYTHING_IPC_DRIVE` / `_ROOT` = `0x2`), :435–:437 | verified |
| `search_flags` bits (match case / whole word / path) | `MATCHCASE=0x1`, `MATCHWHOLEWORD=0x2`, `MATCHPATH=0x4`; send `0`, :423–:425 | verified |
| Sort types | `SORT_NAME_ASCENDING=1` (:678), `SORT_DATE_MODIFIED_DESCENDING=14` (:691) | verified |
| `EVERYTHING_IPC_ALLRESULTS` | `0xFFFFFFFF`, :454 | verified |
| `EVERYTHING_IPC_QUERY2` layout | 7 × DWORD (`reply_hwnd`, `reply_copydata_message`, `search_flags`, `offset`, `max_results`, `request_flags`, `sort_type`) = 28 bytes, then NUL-terminated UTF-16 query, :755 | verified |
| `EVERYTHING_IPC_LIST2` layout | 5 × DWORD (`totitems`, `numitems`, `offset`, `request_flags`, `sort_type`) = 20 bytes, then `numitems` × `ITEM2`, then item data, :820 | verified |
| `EVERYTHING_IPC_ITEM2` layout | `flags: DWORD`, `data_offset: DWORD` (offset from LIST2 start); requested fields follow in request-flag bit order, :791 | verified |
| Service names `Everything` / `Everything (1.5a)` | per design | confirm on a machine with each installed |
| `-startup` starts the client into the tray without a window | per design | confirm in live check |
