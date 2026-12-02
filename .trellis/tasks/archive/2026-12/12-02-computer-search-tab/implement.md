# Implementation Plan — Computer search tab

Task status: planning. Do not start until this plan is approved and `task.py start` has run.

## Ordered checklist

1. **Locale key** — add `tab.computer_search` with 7 locales (en, zh-TW, zh-CN, de, es,
   pt-BR, ja) in `crates/app/locales/app.yml`. Wording: zh-CN 整机搜索, zh-TW 整機搜尋,
   en "Search this PC", de "PC-Suche", es "Buscar en el equipo", pt-BR "Busca no PC",
   ja "PC 検索".
2. **Explorer state & event** (`crates/app/src/explorer.rs`)
   - Add `computer_page: bool` (default false) + `is_computer_page()` getter.
   - Add `ExplorerEvent::ComputerSearch { text: String }`.
   - `tab_title()`: return `t!("tab.computer_search")` when `computer_page`.
3. **Scope flow** (`explorer_scope.rs`, `explorer_filters.rs`)
   - Route the scope chip, scope-row keyboard selection and activation, widen buttons,
     and Ctrl+K to user scope selection. A normal pane requesting Computer emits the
     event and returns. Keep `set_scope` as the local executor and block departure
     from Computer while the flag is set.
   - Initialize new and moved search panes by seeding the input and query before
     entering Computer scope. Reuse existing query and focus helpers for later updates.
     Remove the old Explorer CLI wrapper once the Workspace caller uses the new flow.
4. **Esc / navigation semantics** (`explorer.rs`)
   - `reset_filter`: clear both text values and call `on_query_changed` in a search
     pane so the pending query and results are cleared while Computer scope remains active.
   - Clear `computer_page` before the existing reset in non-Refresh `go_to`.
5. **Panel rendering** (`explorer_scope.rs`)
   - Omit scope controls in both `render_scope_strip` and `panel_rows`. Update
     keyboard entry and missing-cursor recovery to select a visible item.
   - Omit widen buttons and suppress `SearchInFolder` on search results
     (`explorer_menu.rs`, `search_in_folder`).
6. **Workspace integration** (`workspace.rs`)
   - Handle `ComputerSearch` in the existing event callback using the located source
     pane for tab placement, backing path and filter reset.
   - Share destination lookup and activation with the CLI. Use `open_tab` for a new tab.
     On reuse, dismiss the destination overlay, apply non-empty text and always focus the box.
   - `Workspace::search_computer` dismisses the covering source page and preserves
     the source pane's query and scope while opening or reusing the destination.
   - `tab_showing`: skip `computer_page` panes.
7. **Cross-window moves** (`workspace_tabmove.rs`)
   - Add the optional query to the pane snapshot and restore it via the shared search
     initialization path for both adoption and tear-off.
   - In a destination with a search pane, reject an incoming search tab before
     insertion. Detach the source only when the destination reports success.
8. **Tests**
   - New GPUI tests (prefer `crates/app/src/tests_tabs.rs` or a new
     `tests_computer_search_tab.rs` modeled on `folder_keys_work_on_home`):
     - selecting Computer opens at source+1 or after the pinned group. Only the new pane
       runs the query and the source returns to its folder listing with an empty box.
     - reuse with new text and empty Ctrl+K while the destination is covered. The search
       box takes focus in both cases and an empty request preserves the current query.
     - Ctrl+K from Home dismisses the page and follows existing page-tab cleanup.
     - the scope row is absent and keyboard focus can reach filter controls.
     - Esc shows the prompt with the backend ready. A pending response cannot restore
       results. Opening a folder result leaves the search page in an unpinned pane.
     - `Workspace::search_computer` opens or reuses the search tab and preserves source
       filter state after the source overlay steps aside.
     - folder lookup with one-tab-per-folder enabled skips the still-open search pane
       and uses or creates a normal folder tab.
     - moving or tearing off retains the search query. A drop onto a window with a
       search pane keeps both tabs and queries in their original windows.
   - Update existing workspace tests that assert inline Computer scope after Ctrl+K/scope
     actions (known: `tests_tabs.rs:1730 folder_keys_work_on_home`; scan
     `tests_everything.rs`, `tests_similar_results.rs`, `tests_top_bar.rs` for workspace-level
     scope assertions).
   - Keep direct Explorer `set_scope(Computer)` tests on the local execution path.
9. **Spec update** — after acceptance, extend
   `.trellis/spec/arke-app/backend/everything-search.md` (or add a small spec note) with the
   search-tab state/event contract.

## Validation commands

```bash
cargo fmt --check
cargo clippy -p arke-app --all-targets
cargo test -p arke-app ui_text_comes_from_locales -- --test-threads=1
# targeted
cargo test -p arke-app computer_search -- --test-threads=1
# full app suite (compare failures with baseline and rerun individually)
cargo test -p arke-app -- --test-threads=1
```

No `--lib`, no nextest, always `--test-threads=1`; do not pipe through `tail` (masks exit
codes). Core crate untouched (no core tests needed unless code moves there).

## Risky files / rollback points

- `crates/app/src/explorer_scope.rs` — check both rendered and keyboard scope controls.
- `crates/app/src/workspace.rs` — check event-source identity, cleanup and focus order.
- `crates/app/src/workspace_tabmove.rs` — check that destination rejection leaves the
  source attached.
- `workspace.rs::tab_showing` — a wrong guard breaks one-tab-per-folder.
- Rollback: revert the implementation commit(s); no persisted schema changed.

## Done when

- PRD acceptance criteria pass via the new tests + manual spot check (Everything
  starting/loading states, `arke.exe --search`).
- Full suite / clippy / fmt clean as scoped above; locale test green.
