# Computer search tab ("整机搜索")

## Goal

Switching to the whole-PC ("整台电脑") search scope must move the search into a dedicated
**"整机搜索" tab** that stays available while the window is open. Results,
filters, and all backend states render inside that tab. The tab is created on first use and
reused afterwards, so the origin folder tab stays a normal folder tab.

## Background (confirmed facts)

- Whole-PC results currently render inline in the active folder tab: `Scope::Computer`
  switches the same pane (`crates/app/src/explorer_scope.rs:250-286` `set_scope`, results via
  `run_global` at `explorer_scope.rs:580-619`); the tab title stays the folder name
  (`crates/app/src/explorer.rs:1582-1589` `tab_title`).
- Entry points that reach `Scope::Computer`: the scope strip chip and the "widen" buttons
  (`explorer_scope.rs:355-400`, `:796-810`), Ctrl+K `FocusComputerSearch`
  (`explorer.rs:3406-3412`), `Explorer::search_computer`
  (`crates/app/src/explorer_filters.rs:241-249`), the CLI/instance request
  `arke.exe --search` (`crates/app/src/instance.rs:91`, `main.rs:1359-1371`,
  `workspace.rs:2502-2512`), and tests calling `set_scope` directly.
- Tabs are folder-backed panes (`workspace.rs:1767` `open_tab`); Home/Settings/Recycle Bin are
  pages opened in their own tab through `open_page_tab` (`workspace_pages.rs:298-303`).
  Explorer↔Workspace communication uses gpui events (`ExplorerEvent`,
  `explorer.rs:475`, handled in `workspace.rs:1542+`).
- The whole-PC backend states the panel must keep showing live in `GlobalSearch`
  (`.trellis/spec/arke-app/backend/everything-search.md`): Everything Ready / Starting /
  LoadingDb / FailedCooldown / InstalledOffline / Unavailable, plus the built-in index and the
  "not enabled" card.
- UI text is locale-driven: every `t!` key needs all 7 locales (en, zh-TW, zh-CN, de, es,
  pt-BR, ja) in `crates/app/locales/app.yml`; raw CJK literals in `app`/`core` sources are
  rejected by `ui_text_comes_from_locales` (`crates/app/src/tests.rs:6643`).
- User decisions: create a Trellis task with planning (done); **reuse a single search tab**
  instead of opening one per search.

## Requirements

- **R1 — Open or reuse one search tab per window.** The scope chip, its keyboard equivalent,
  Ctrl+K and the widen buttons move the source pane's text to **"整机搜索"** and return that pane
  to its normal folder listing with an empty box. A new search tab opens immediately after the
  source tab, or after the pinned group if inserting there would split the group. Reuse activates
  the existing search pane, dismisses any page covering it, and focuses its search box even
  when the incoming text is empty. A non-empty request replaces the current search text.
  `--search` uses the same destination flow with its own text, dismisses any page covering the
  source, and preserves the source folder pane's query and scope.
- **R2 — Search tab content.** The tab is fixed to the whole-PC scope. Its scope row and
  widen buttons are hidden and absent from keyboard traversal. Ctrl+F, Ctrl+Shift+F, Ctrl+K and
  toggle-search-mode keep whole-PC scope. Everything else reuses the
  existing search UI unchanged: query editing, filters, similar results, sort, deletion,
  preview, and every backend state (Everything starting/loading/failed, index building,
  not-enabled card with its enable button, `content:` unavailable hint).
- **R3 — Keyboard/mouse semantics.** Esc clears the query and any old results in place,
  showing the prompt when the backend is ready. An existing backend status card may take
  precedence. Opening a folder result navigates the same unpinned pane into it and changes
  its title to the folder name. A pinned pane follows the existing pinned-folder navigation
  rules. Opening a file keeps the search page. Closing, splitting and reordering follow
  ordinary tab behavior. A tab moved to another window carries its search pane and query.
  If the destination already has a search pane, the move is rejected and both tabs stay put.
- **R4 — Title.** Tab title and window title (format `"<title> - Arke"`) show the localized
  "整机搜索" (en "Search this PC", zh-TW 整機搜尋, zh-CN 整机搜索, de "PC-Suche",
  es "Buscar en el equipo", pt-BR "Busca no PC", ja "PC 検索"). The path bar may keep showing
  the origin folder (current behavior).
- **R5 — Coexistence with folder tabs.** The "one tab per folder" reuse
  (`workspace.rs:1782-1802`, `tab_showing` at `:1832-1846`) must not treat the search tab as
  the folder tab of its underlying folder; opening that folder in a tab still yields a normal
  folder tab.
- **R6 — Session.** The search tab is not persisted specially: after restart it restores as
  the plain folder tab of its underlying folder (search state is not restored).

## Acceptance Criteria

- [ ] AC1: Choosing 整台电脑 with `report` opens and focuses the search box in the new tab
  at the R1 insertion point. Only the new pane runs the whole-PC query. The source pane
  shows its folder listing with an empty search box.
- [ ] AC2: Triggering whole-PC search again from another tab focuses the same search tab and
  replaces its query with the new text without increasing the tab count. Ctrl+K with an
  empty box dismisses any covering page on the destination and focuses its search box
  with the existing query intact.
- [ ] AC3: In the search tab, typing edits and runs whole-PC queries; all backend states
  (Everything ready/starting/loading DB/failed, index building, disabled card + enable,
  `content:` hint, similar results, filters, sorting, deletion) behave exactly as the current
  inline pane does. The scope row and widen buttons are absent. Entering the search
  panel with the keyboard reaches an available control and allows filter navigation.
- [ ] AC4: With the backend ready, Esc clears the query and results and shows the prompt in
  place. A pending response cannot restore the old results. Opening a folder result in an
  unpinned pane converts it to a normal folder pane. Opening a file result keeps the page.
- [ ] AC5: `arke.exe --search <text>` opens or reuses the search tab with the query running.
  Home/Settings steps aside when covering the source. Its underlying pane retains its query
  and scope.
- [ ] AC6: Tab title and window title use the new localized key in all 7 locales; no raw CJK
  literals in sources (`ui_text_comes_from_locales` passes).
- [ ] AC7: Workspace-level tests cover open/reuse/origin-reset/Esc/navigation/one-tab-per-folder;
  the app test suite passes (modulo the known env/order-dependent failures), clippy and fmt
  clean. With one-tab-per-folder enabled and the search pane still open, opening its backing
  folder resolves to a normal folder pane. If none exists, a normal folder tab is created.
- [ ] AC8: Moving a search tab to a window without one, including tearing it off into a new
  window, retains the search scope and query and reruns the query there. Dropping it onto a
  window that already has one leaves both tabs and queries intact.

## Out of Scope

- Multiple simultaneous search tabs, or a "new tab per search" mode.
- Restoring search state/results after restart.
- A distinct tab icon for the search tab.
- Any change to the Everything / built-in index backends or to result rendering/ranking.
- API surface changes beyond what already exists (`location_of` already reports
  `Location::Search { path: None }` for whole-PC scope, `api.rs:687-707`).

