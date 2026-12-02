# Prefer Everything for PC-wide search

## Goal

When voidtools Everything is available on the user's computer, prefer Everything as the search backend for "This PC" (`整台电脑` / `Scope::Computer`) searches and display its results directly in Arke, avoiding duplicate local indexing while preserving Arke's search UX, filters, exclusions, and ranking.

## Background & Confirmed Facts

- **Current PC-wide search entry (`crates/app/src/explorer_scope.rs`)**:
  - `Scope::Computer` dispatches searches via `Explorer::run_global` (`explorer_scope.rs:564-600`) to `GlobalSearch::search` (`crates/app/src/global_search.rs:544-607`), converting `Found { exact, similar }` via `to_results` (`explorer_scope.rs:186-222`) into `SearchResults` (`root: PathBuf::new()`, full path in `SearchHit.rel`).
  - `Explorer::computer_placeholder` (`explorer_scope.rs:669-703`) checks `Self::computer_enabled(cx)` (`explorer_scope.rs:623-625`), which currently checks `GlobalSearch::enabled()` (`settings.global_search`, `false` by default). When false, `computer_off_state` (`explorer_scope.rs:705-755`) shows `尚未开启整台电脑搜索` (`scope.computer_off` in `crates/app/locales/app.yml:408`) and an `开启` button.
  - `Explorer::contents_unavailable` (`crates/app/src/explorer_filters.rs:311-319`) disables `content:` searches under `Scope::Computer` with `整台电脑无法使用：索引只有文件名`.
  - `Explorer::computer_info` (`explorer_scope.rs:628-654`) and `index_controls` (`explorer_scope.rs:1230-1293`) display `index_status_text(cx)` and the `arke-indexd` / rebuild controls.
- **Query, ranking, and exclusions (`crates/core/src/index_query.rs`, `crates/core/src/rank.rs`, `crates/app/src/settings.rs`)**:
  - `iq::Query` parses `ext:`, `*.ext`, `size:`, `dm:`, `file:`, `folder:`, `type:` (`TypeFilter` backed by `kind_for_extension` in `crates/core/src/filetype.rs`), `content:`, and name/path terms.
  - `arke_core::rank::merge` combines index hits with `SearchHistory` `frecent_hits` and orders by `MatchClass` (`Exact > Prefix > Contains > Fuzzy`), score + `frecency_bonus` + `path_bonus`, and shorter path.
  - `Settings` (`crates/app/src/settings.rs:596-611`) stores `global_search`, `search_skip_build_dirs`, `search_history`, `search_skipped_drives`, `search_excluded`, and network search settings; `Settings > Search` (`crates/app/src/workspace_settings.rs:4426-4479`) dims sections via `needs(on, section)` when `global_search` is false, and folder context menus (`crates/app/src/explorer_menu.rs:1727`, `crates/app/src/global_search.rs:861-885`) check `local_search_state(st, path)`.
- **Windows Everything mechanism**:
  - The Windows services `"Everything"` (v1.4) and `"Everything (1.5a)"` (v1.5 alpha) provide elevated NTFS MFT/USN access to Everything itself; the running Everything desktop/tray client exposes IPC (`WM_COPYDATA` IPC2 via `EVERYTHING_TASKBAR_NOTIFICATION` and `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)`).
  - Launching the installed Everything executable with `-startup` starts Everything silently into the system tray (no main window shown) so IPC becomes available.
  - `crates/app/Cargo.toml` already enables `Win32_System_DataExchange` and `Win32_UI_WindowsAndMessaging` (and `crates/indexd` already uses `Win32_System_Services` SCM APIs).

## Requirements

- **R1 — Prefer Everything without built-in index gate or duplicate indexing**:
  - Add `search_use_everything: bool` (default `true`) to `Settings` and expose a toggle in Settings > Search.
  - When `search_use_everything` is `true` and Everything is available (IPC active or an Everything Windows service is installed so Everything can be launched), `Scope::Computer` ("整台电脑") is enabled immediately without requiring `settings.global_search == true` (no `尚未开启整台电脑搜索` gate).
  - While Everything is active as the local search backend, Arke must not start or maintain its own local `IndexService` walk/index (`GlobalSearch::service`). Accepted consequence (deliberate, see Out of Scope): `GlobalSearch::local_service()` is `None` then, so folder sizes (`explorer_sizes.rs`) and the Properties dialog (`properties.rs`) compute sizes by walking instead of from the index, even when `settings.global_search == true`.
  - When `search_use_everything` is `false` or Everything is unavailable, fall back to Arke's existing `global_search` setting and `IndexService` flow.

- **R2 — Everything IPC detection, silent background launch, and resilient fallback**:
  - Support both Everything 1.4 (`EVERYTHING_TASKBAR_NOTIFICATION`, service `Everything`) and Everything 1.5 / 1.5a (`EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)` / unnamed, service `Everything (1.5a)`), using native Win32 `WM_COPYDATA` IPC2 (`EVERYTHING_IPC_COPYDATA_QUERY2W`) without bundling third-party DLLs or `es.exe`.
  - When both variants are present: a live IPC window wins (1.4 class checked first, then 1.5a); when neither is live, auto-launch tries the installed services in the same order, at most one launch attempt per variant per cooldown window, and the first variant to reach IPC answers queries.
  - Send IPC2 queries with `search_flags = 0` (case-insensitive, substring, whole-word off, path matching off) so the user's own Everything search options never change Arke's results.
  - An Everything client running elevated without the service cannot be queried by unelevated Arke (UIPI blocks the query direction); treat that as an IPC failure and fall back per R1, never try to bypass it.
  - If Everything IPC is already reachable, query it directly on a background thread.
  - If IPC is not reachable but an Everything Windows service is installed, parse its service image path via SCM and silently launch Everything in the background (`-startup`, non-elevated `CreateProcessW`, never triggering UAC or popping a GUI window), then wait briefly for IPC and database readiness (`EVERYTHING_IPC_IS_DB_LOADED`) before running the query.
  - Guard auto-launch against repeated spawn loops (cooldown / single-attempt tracking) and fall back cleanly to Arke's built-in `global_search` behavior if launch or IPC fails.
  - Handle "database still loading" / "starting Everything" states cleanly in UI placeholders and auto-refresh results once Everything becomes ready.

- **R3 — Arke-aligned query translation, filtering, exclusions, and ranking**:
  - Keep `content:` disabled under `Scope::Computer` (`iq::without_content` and existing `contents_unavailable` UI behavior).
  - Translate Arke's `iq::Query` terms and filter-panel facets (`type:`, `ext:`, `*.ext`, `size:`, `dm:`, `file:`, `folder:`, `folder\name`, quotes, `!` exclusions, `'exact`, `^prefix`, `suffix$`) into Everything query syntax.
  - Apply Arke's exclusions in a Rust post-pass (the Everything query may carry `!` terms as a pre-filter, but the post-pass is authoritative): `search_skipped_drives`, `search_excluded`, `search_skip_build_dirs` when enabled (build and package-cache folders by name), `show_hidden` behavior consistent with `GlobalSearch`, and the folders Arke's index never enters (`arke_core::index::is_skipped_dir`: `$RECYCLE.BIN`, `System Volume Information`, `$Windows.~BT`, ...), checked on every path component. Everything does return those, so without this filter "This PC" would list recycle-bin and system-restore contents.
  - Keep Arke's name semantics: build `PathMatcher` from the parsed query per `NameMatch` (`Exact`, then `Similar` when looked for) and drop Everything items it doesn't match, keeping its score and highlights. `'`, `^`/`$`, `!`, `folder\name` and the exact/similar split then behave exactly as with the built-in index instead of depending on query translation being perfect.
  - Verify filter compliance via `iq::Query::accepts` for Arke-translated filters and rerank via `arke_core::rank::merge`, adding visited items through `arke_core::rank::frecent_hits` on the `SearchHistory` snapshot (frecency, `MatchClass`, `path_bonus`), capped at `MAX_COMPUTER_HITS` (`1_000`).
  - If `settings.global_search` is also enabled with `NetIndex` shares, merge network share hits with Everything local hits without duplicates.

- **R4 — Search panel status, Settings UI, context menu, and i18n**:
  - In `Scope::Computer`, display Everything-specific status in the panel and bottom context bar (e.g., powered by Everything, starting Everything, loading Everything database) and hide Arke's local `arke-indexd` service/rebuild buttons while Everything is the active backend.
  - In Settings > Search, add the Everything toggle and keep Search Ranking (`search_history`) and Search Scope (`search_skipped_drives`, `search_excluded`) active (not dimmed) whenever Everything is active, even when `settings.global_search == false`.
  - Allow folder context-menu exclusions (`global_search::local_search_state`) when Everything is active.
  - Add all new user-facing locale strings across all 7 languages in `crates/app/locales/app.yml` (passing `ui_text_comes_from_locales`).

## Acceptance Criteria

- [ ] **AC1 (No gate & no duplicate local index when Everything active)**: With `settings.global_search == false` and `settings.search_use_everything == true`, when an Everything backend/service is available, switching to `Scope::Computer` does not show `尚未开启整台电脑搜索`, displays the search prompt / results directly, and `GlobalSearch` does not build a local `IndexService` index.
- [ ] **AC2 (IPC query & result rendering)**: Typing queries (plain names, paths `dir\name`, `ext:`, `*.ext`, `type:`, `size:`, `dm:`, `file:`, `folder:`) in `Scope::Computer` queries Everything via IPC2 on a background thread, renders matching files and folders with name, path, size, modified time, and highlights, and supports Arke sorting, selection, preview, open, and context menu actions.
- [ ] **AC3 (Silent auto-start when Everything service installed but IPC offline)**: When Everything IPC is initially absent while an Everything Windows service (`Everything` or `Everything (1.5a)`) is installed, Arke silently launches Everything with `-startup` without showing a GUI window or UAC prompt, waits for IPC/DB readiness, executes the search, and avoids spawning repeatedly on subsequent queries or failures.
- [ ] **AC4 (Graceful fallback)**: When `search_use_everything == false`, or Everything is not installed / fails to start / stops responding, `Scope::Computer` falls back to Arke's existing `global_search` flow (`尚未开启整台电脑搜索` when off, or `IndexService` when on).
- [ ] **AC5 (Arke filtering, exclusions, ranking, and Settings)**: Results respect `search_skipped_drives`, `search_excluded`, `search_skip_build_dirs`, never include items under `is_skipped_dir` folders (recycle bin, `System Volume Information`, ...) or hidden items when `show_hidden` is off, keep Arke's exact/similar name semantics (`'`, `^`/`$`, `!`, `folder\name`), apply `SearchHistory` frecency ranking, and keep `content:` disabled in `Scope::Computer`. Settings > Search shows the Everything toggle and keeps Ranking / Scope / skip-build-dirs controls enabled while Everything is active (only the `arke-indexd` service card is hidden); context-menu local folder exclude/include works even when `global_search == false`. With Everything `Ready`, an empty result reads as "no matches" rather than the "still indexing" state, and the context bar does not claim results are incomplete.
- [ ] **AC6 (Quality & i18n checks)**: Unit and GPUI tests pass using mock Everything backends (no live Everything dependency required in CI), `ui_text_comes_from_locales` passes across all 7 locales, and `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, and `cargo test` succeed.

## Out of Scope

- Bundling third-party Everything binaries/DLLs (`Everything64.dll` / `es.exe`) or implementing Everything 1.5 SDK3 named-pipe protocol.
- Installing, configuring, or elevating (UAC) the Everything Windows service itself.
- Indexing or searching file contents (`content:`) in `Scope::Computer`.
- Using Everything for folder-size computation (`GlobalSearch::local_service` remains bound to `IndexService`). Since that index isn't started while Everything is active, folder sizes and the Properties dialog walk the disk in this mode; reversing this would mean keeping a second index, which R1 rules out.
- Mirroring Everything's own options: its exclusion list, "index hidden files" and database location stay the user's, and results depend on them (with hidden indexing off in Everything, `show_hidden` cannot surface hidden files).
