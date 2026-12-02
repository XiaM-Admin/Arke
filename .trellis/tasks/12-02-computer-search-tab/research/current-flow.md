# Research — current whole-PC search flow (file:line anchors)

Gathered while planning 12-02-computer-search-tab. All anchors are `crates/app/src` unless
noted; line numbers are from main at planning time (verify before editing).

## Scope switch (today, inline)

- `explorer_scope.rs:241-247` — `scope()` maps `(search_mode, search_global)`.
- `explorer_scope.rs:250-286` — `set_scope`: keeps text, reruns; Computer ↔ Subfolders resets
  results; `Scope::Here` leaves search mode.
- `explorer_scope.rs:580-619` — `run_global`: serial-guarded whole-PC query, `without_content`,
  `GlobalSearch::search`, 1000-hit cap; results swapped in on arrival.
- `explorer_scope.rs:627-647` — `watch_global` observes `GlobalSearch` (count / Everything
  revision) and re-runs while scope is Computer.
- `explorer_scope.rs:186-238` — `ComputerNotice` + `to_results` (empty root, full path in
  `rel`).
- `explorer_scope.rs:355-400` — panel rows built with the scope row; `bind_scope_actions`
  handles row keys. `:796-810` — "widen scope" buttons on a no-match card.

## Search mode / filter lifecycle

- `explorer.rs:3069-3078` — `on_query_changed` → `update_search` (search mode) or live filter.
- `explorer.rs:3081-3089` — `reset_filter`: clears text, leaves search mode (scope → Here).
- `explorer.rs:3104-3129` — `set_search_mode` (stops search, clears results, resets
  `search_global`).
- `explorer.rs:3061-3065` — `InputEvent::Cancel` (Esc in box) → `reset_filter`.
- `explorer.rs:3881-3896` — `escape` action: filter first, then selection.
- `explorer.rs:1710-1751` — `go_to`: every non-Refresh navigation calls `reset_filter` (search
  belongs to the old folder).
- `explorer.rs:3378-3388` — `focus_filter` (Ctrl+F): if box focused and scope != Here, switches
  back to Here.
- `explorer.rs:3406-3412` — `focus_computer_search` (Ctrl+K, bound `explorer.rs:249`,
  page binding `workspace.rs:186`) → `set_scope(Computer)` + focus box.
- `explorer_filters.rs:241-249` — `Explorer::search_computer` (CLI helper): scope Computer +
  `write_query(text, focus)`.
- `explorer_filters.rs:253-275` — `write_query` (private to `explorer::filters`; widen if the
  scope module needs it).

## Events / tabs / pages

- `explorer.rs:475-` — `ExplorerEvent` enum; `explorer.rs:616` — `EventEmitter<ExplorerEvent>`.
- `workspace.rs:1427` — `cx.subscribe_in(&view, window, Self::on_explorer_event)`.
- `workspace.rs:1542-1670+` — handler for all events (place to add `ComputerSearch`).
- `workspace.rs:1767-1802` — `open_tab` / `open_folder_tab` (one-tab-per-folder reuse).
- `workspace.rs:1832-1846` — `tab_showing` (must skip computer-page panes).
- `workspace.rs:2286-2291` — `current_dir` → `home()` fallback.
- `workspace.rs:2502-2512` — `Workspace::search_computer` (CLI `--search` path; see
  `main.rs:1359-1379`, `instance.rs:91` `Request::Search`).
- `workspace_pages.rs:282-303` — `go_to_page`, `open_page_tab` (new tab at active+1, opener
  remembered, current folder under it).
- `workspace_pages.rs:335-354` — `window_title` (`<page or tab_title> - Arke`).
- `explorer.rs:1582-1589` — `tab_title` (folder name / place name; None → "Arke").
- `workspace_pages.rs:365-377,416-425` — test helpers `tab_titles_for_test`,
  `shown_page_for_test`.

## Backend states to preserve (spec)

- `.trellis/spec/arke-app/backend/everything-search.md` — EverythingState machine,
  `everything_revision` re-query contract, status texts, FakeEverything test pattern.

## i18n & guards

- `crates/app/locales/app.yml` — single file, 7 locales per key (en, zh-TW, zh-CN, de, es,
  pt-BR, ja).
- `crates/app/src/tests.rs:6643-6670+` — `ui_text_comes_from_locales`: rejects raw CJK string
  literals in `app`/`core` sources (escapes like `\u{641c}` are the convention) and requires
  every `t!` key in all locales.

## Tests that may assume inline Computer scope (check & update)

- `tests_tabs.rs:1730-1784` — `folder_keys_work_on_home`: Ctrl+K keeps the same tab and sets
  Computer scope (will change: a search tab opens).
- `tests_tabs.rs:1789+` — Enter-on-found-folder test uses Ctrl+F/Subfolders (unaffected).
- `tests_everything.rs`, `tests_similar_results.rs`, `tests_top_bar.rs:1191` — scan for
  workspace-level scope assertions. Explorer-level `set_scope` tests exercise the local executor.

## Review evidence

- `third_party/gpui-pre/src/app/context.rs:739` and
  `third_party/gpui-pre/src/app.rs:1436`, `:2148` — the vendored GPUI enqueues events and
  delivers them at the end of an update.
- `explorer_scope.rs:349`, `:383`, `:1033` — keyboard entry, cursor recovery and visible
  scope controls have separate call sites.
- `text_input.rs:289` — programmatic clearing notifies the view. The caller must
  explicitly update the query pipeline.
- `workspace.rs:1997`, `:2029` and `workspace_pages.rs:154` — insertion respects the pinned
  group, pane activation favors overlay focus, and dropping a shown page keeps the tab.
- `workspace_tabmove.rs:200`, `:336`, `:400` — the source detaches after landing, and the
  receiving window reconstructs panes from the transfer snapshot.

## Test/validation conventions (from journal)

- App suite: `cargo test -p arke-app -- --test-threads=1`; ~12 known env/order-dependent failures
  (rerun individually). No `--lib`, no nextest; don't pipe through `tail` when checking exit
  codes. Clippy + fmt clean expected. The package is `arke-app` (not `arke`).
