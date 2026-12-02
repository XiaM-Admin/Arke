# Implementation Plan: Prefer Everything for PC-wide Search

## Ordered Checklist

1. **Share reusable helpers in `arke-core`** (`crates/core/src/filetype.rs`, `crates/core/src/index_query.rs`, `crates/core/src/index.rs`, `crates/core/src/time.rs`)
   - Expose extension lists / helper for `TypeFilter` (`TypeFilter::extensions()`) without duplicating extension tables from `kind_for_extension`.
   - Expose the name matcher (`PathMatcher` is `pub(crate)` at `index.rs:406`; expose it or add `pub fn match_hit(query, names, path) -> Option<(u32, Vec<Range<usize>>)>`). `arke-app` uses it to filter (not only highlight) Everything hits, so exact/similar, `'`, `^`/`$`, `!` and `folder\name` behave as in the index.
   - Expose a public constructor for `IndexHit` (`IndexHit::new` is `pub(crate)` at `index.rs:385`, `score` is private): without it `arke-app` cannot build hits for `rank::merge` / `Found`.
   - Already public, use as-is: `is_skipped_dir` / `is_named_build_dir` (`index.rs:77`, `:141`), `arke_core::time::{system_time_from_filetime, filetime_from_system_time}` (`time.rs:48`, `:65`), `arke_core::rank::frecent_hits` (`rank.rs:231`).
   - Unit tests for `TypeFilter::extensions()` consistency with `kind_for_extension`, and for `match_hit` against `IndexService::search_until` on the same fixture (same accept/reject set).

2. **Add `search_use_everything` setting** (`crates/app/src/settings.rs`)
   - Add `pub(crate) search_use_everything: bool` next to `global_search` (`settings.rs:596`) and `search_use_everything: true` in `impl Default for Settings` (`settings.rs:840`). `Settings` already has struct-level `#[serde(default)]` (`settings.rs:560`): no field attribute, no migration (the "Base" case in `.trellis/spec/arke-app/backend/settings-json.md`).
   - Update `settings::tests` for default `true`, serialization round-trip, and missing-key backward compatibility in `parse_settings` and `parse_export`.

3. **Implement Everything IPC & SCM integration** (`crates/app/Cargo.toml`, `crates/app/src/everything.rs`)
   - Enable `"Win32_System_Services"` feature in `crates/app/Cargo.toml`.
   - Pull the official `everything_ipc.h` from the voidtools SDK and fill in the "constants to confirm" table in `research/everything-integration.md` (window classes, `EVERYTHING_WM_IPC`, `EVERYTHING_IPC_IS_DB_LOADED`, `EVERYTHING_IPC_COPYDATA_QUERY2W`, request-flag bits, `EVERYTHING_IPC_FOLDER`, sort type 14; cite the SDK version) before writing any `unsafe` code, then verify struct packing and `LIST2` / `ITEM2` response parsing against it.
   - Implement `EverythingClient` trait + real Win32 client:
     - `probe()`: detect IPC window (`EVERYTHING_TASKBAR_NOTIFICATION` and `_(1.5a)`), DB loaded state, and SCM services (`Everything`, `Everything (1.5a)` -> exe path + instance + running state).
     - `launch_background()`: parse exe path from service `lpBinaryPathName`, spawn `<exe> [-instance "1.5a"] -startup` via non-elevated `CreateProcessW` (`SW_HIDE`, `CREATE_NO_WINDOW`), handle `ERROR_ELEVATION_REQUIRED` and failures safely.
     - `query()`: temporary `HWND_MESSAGE` window with `ChangeWindowMessageFilterEx` (`WM_COPYDATA`), bounds-checked `EVERYTHING_IPC_LIST2` / `EVERYTHING_IPC_ITEM2` decoder, `FILETIME` -> `SystemTime` via `arke_core::time::system_time_from_filetime`, cancellation/timeout handling. Always send `search_flags = 0`; `reply_copydata_message` is a per-query counter so late replies to cancelled queries are dropped.
   - Implement pure `translate_query(&iq::Query, skip_drives, excluded)` (`dm:` goes out as local ISO8601 bounds from `parsed.modified` + `Clock::utc_offset` — Everything 1.4 rejects FILETIME-number bounds, live check 2026-12-02; design §3.1) and the post-filter (skipped drives / excluded / `is_skipped_dir` components / `is_named_build_dir` when `search_skip_build_dirs` / hidden / `accepts`) + `PathMatcher` name filter with score and highlights + `arke_core::rank::frecent_hits` / `merge` pipeline (including fuzzy/similar wildcard fallback when requested).
   - Extensive unit tests for query translation (all facets, `dm:` as local ISO bounds incl. exclusive `hi`, exclusions, paths, `search_flags == 0`), binary `EVERYTHING_IPC_LIST2` reply decoding (valid, truncated, out-of-bounds offsets, folders vs files), post-filter (recycle bin / `System Volume Information` dropped, `node_modules` dropped only with `search_skip_build_dirs`, hidden dropped when `!show_hidden`), SCM image path parsing, and launch cooldown/fallback state machine with a fake `EverythingClient` (one attempt per variant per cooldown window; 1.4 before 1.5a).

4. **Integrate Everything into `GlobalSearch`** (`crates/app/src/global_search.rs`)
   - Manage `EverythingState` (`Unavailable`, `InstalledOffline`, `Starting`, `LoadingDb`, `Ready`, `FailedCooldown`) and `use_everything` flag synced from `SettingsStore`.
   - Run initial probe on a background thread (`Roots::LocalDrives` only; allow injecting fake `EverythingClient` in tests).
   - Ensure `GlobalSearch::enabled()` is `true` when Everything is active, skip starting local `IndexService` while Everything is active (so `local_service()` is `None` and `status.count` stays `None`; see design §4.1/§4.2 for the consequences), and fall back to `IndexService` / `global_search` when Everything is disabled or unavailable/failed.
   - Expose `everything_state()` plus a `state_revision` bumped on every transition, so `Explorer::watch_global` re-runs `run_global` when the state changes (`total_count()` alone never changes in this mode).
   - When a search starts while `EverythingState::InstalledOffline`, trigger silent `-startup` launch on the search/worker thread, notify state transitions (`Starting` -> `LoadingDb` -> `Ready`), and execute the query once ready.
   - Combine Everything hits with `SearchHistory` `frecent_hits` + `arke_core::rank::merge` (and `NetIndex` if `global_search` is enabled).
   - Update `local_search_state` to take `pc_search_on: bool` (dropping its `st.global_search` check) and have `explorer_menu.rs` pass `GlobalSearch::enabled()`; update its unit tests to pass the flag explicitly.

5. **Update Explorer, Settings UI, and Locales** (`crates/app/src/explorer_scope.rs`, `crates/app/src/explorer_menu.rs`, `crates/app/src/workspace_settings.rs`, `crates/app/locales/app.yml`)
   - `explorer_scope.rs`: update `watch_global` to re-query when `everything_state()` changes; update `index_incomplete` (true only while Everything is `Starting`/`LoadingDb`, false once `Ready`), `computer_placeholder`, `shows_building_state`, `index_status_text`, and `index_controls` (empty while Everything is active) for Everything states.
   - `workspace_settings.rs`: add the Everything toggle in `search_page`; skip-build-dirs, Ranking and Scope stay interactive while Everything is active; the `arke-indexd` service card is shown only when `global_search && !using_everything`.
   - `explorer_menu.rs`: pass accurate PC-search active state to `local_search_state`.
   - `crates/app/locales/app.yml`: add all new keys in all 7 languages (`en`, `zh-TW`, `zh-CN`, `de`, `es`, `pt-BR`, `ja`).

6. **Tests & Validation**
   - Add GPUI integration tests (`crates/app/src/tests.rs` or dedicated test module) with a mock `EverythingClient` covering:
     - AC1: `global_search == false` + Everything available -> no `尚未开启整台电脑搜索` gate, searches return Everything hits, local `IndexService` not built.
     - AC2: Query translation & display (filters, highlights, sorting).
     - AC3: Service installed + IPC offline -> silent auto-launch invoked once, state transitions `Starting` -> `Ready`, results appear; launch failure falls back without looping.
     - AC4: Toggle `search_use_everything = false` -> falls back cleanly to built-in `global_search` gate/index.
     - AC5: Exclusions, always-skipped folders (`$RECYCLE.BIN`, `System Volume Information`) and `node_modules` (with `search_skip_build_dirs`) dropped, hidden dropped when `!show_hidden`, exact/similar plus `'` / `^` / `$` / `folder\name` semantics identical to the index path, `SearchHistory` frecency ranking, `content:` disabled in `Scope::Computer`.
     - Readiness: with Everything `Starting`/`LoadingDb` the placeholder shows the Everything status and `index_incomplete` is true; the fake client flips to `Ready` → `watch_global` re-runs the query once, results appear, `index_incomplete` is false, and an empty result reads as "no matches" without `results_incomplete`.
   - Run full validation:
     - `cargo fmt --all --check`
     - `cargo clippy --locked --workspace --all-targets -- -D warnings`
     - `cargo test --locked -p arke-core`
     - `cargo test --locked -p arke-app -- --test-threads=1`
     - Optional live verification if Everything is installed on the host machine.

## Risky Files & Rollback Points

- `crates/app/src/global_search.rs`: core state transitions between Everything and built-in `IndexService` (+ `NetIndex`). Keep `EverythingState` isolated so disabling `search_use_everything` immediately restores 100% original `IndexService` path.
- `crates/app/src/everything.rs`: raw Win32 `WM_COPYDATA` buffer parsing and `CreateProcessW`. Guard all slice bounds strictly and never hold locks across Win32 message calls.
- `crates/app/src/explorer_scope.rs`: UI placeholders and `watch_global` trigger conditions; verify existing `Scope::Computer` tests (`whole_pc_results_put_what_you_open_first`, `tests_similar_results.rs`, etc.) stay green.
