# Full-Path Hover Tooltip on Search Result Locations

## Goal

On the whole-PC search page (the "computer search" tab), resting the mouse over a result's path (the Location column) shows the standard hover bubble with the complete path, so leading folders elided by the fixed column width stay discoverable without opening anything.

## Background and Confirmed Repository Evidence

- The whole-PC search page is the singleton computer search tab; it reuses the one search pane and its result rows (`search_row`). Evidence: `.trellis/spec/arke-app/backend/everything-search.md` (scenario "The computer search tab"); `crates/app/src/explorer_view.rs:1845-1927`.
- The Location cell (`location_cell`) renders at a fixed `prefs::location_width()`, keeps the end of long paths and cuts the start (`text_ellipsis_start`); it is already an interactive link (hover underline, press opens the folder with the hit selected). Evidence: `crates/app/src/explorer_view.rs:1931-1955`.
- The cell text comes from `search_location`: the hit's parent folder; absolute for whole-PC search, `base.join(parent)` for "search in this folder", and `t!("list.here")` for hits directly in that base. Evidence: `crates/app/src/explorer_view.rs:2548-2558`.
- Standard tooltip infrastructure exists: `view::tooltip` builds the themed `workspace::Tooltip` card (below the pointer, wraps text longer than 48 chars at `theme::tooltip_max_w()`, hidden while a menu is open). Evidence: `crates/app/src/explorer_view.rs:2782-2787`; `crates/app/src/workspace.rs:4106-4220`.
- Precedent for an always-on tooltip on a path/link, not gated on truncation: the preview pane's Location link uses `.id("pane-location").tooltip(crate::workspace::tooltip(...))`; tab rows also always show their folder's full path on hover. Evidence: `crates/app/src/explorer_preview.rs:2766-2778`; `crates/app/src/tests_tabs.rs:3613`.
- Cut-off column names get a tooltip only when measured as cut, but that path needs the window handle, which the search row rendering does not thread through today. Evidence: `crates/app/src/explorer_columns.rs:392-399,742-770`.
- The a11y item label already includes the full location, so screen readers are covered. Evidence: `crates/app/src/explorer_view.rs:1861-1875`.
- Test idioms exist: the cell exposes a `location:{rel}` debug selector; tooltip tests hover, advance ~800 ms, then look for the `tooltip-card`. Evidence: `crates/app/src/explorer_view.rs:1939`; `crates/app/src/tests_views.rs:1216`; `crates/app/src/tests_search_select.rs:111`; `crates/app/src/tests_top_bar.rs:1129-1135`.

## Requirements

- **R1 — Hover bubble:** Resting the mouse over a search result's Location cell shows the standard app tooltip card, above the pointer, whose text is the complete location string the cell renders (untruncated, leading folders included). Always on (not only when elided); no click or keyboard gesture required.
- **R2 — Standard tooltip only:** Reuse the `workspace` tooltip card (its styling, show delay, long-text wrap, and menu-open suppression); only the placement differs (`workspace::tooltip_above`). No ad-hoc bubble, no new locale strings, no new theme values.
- **R3 — Nothing else changes:** Double-click on the path still opens the containing folder with the hit selected; the cell draws no link affordances (no pointer cursor, no hover underline). Selection/cursor, keyboard navigation, a11y labels, scrolling, and dragging the Location header divider are unaffected. The tooltip must not swallow clicks or hover from the cell.
- **R4 — Scope:** The shared search pane's Location cell wherever it renders (whole-PC search, folder and subfolder search); the whole-PC page is the primary target.

## Acceptance Criteria

- [x] **A1:** Whole-PC search with a hit whose location is wider than the Location column: rest the pointer on the path — a tooltip above the pointer shows the full location including the leading folders. (`tests::everything::hovering_a_whole_pc_result_location_shows_its_whole_path` asserts the card's bottom stays above the mouse)
- [x] **A2:** Moving the pointer off hides the tooltip; hovering does not break double-click-to-open, selection, or dragging the Location header divider. (asserted in the new test; `double_click_on_location_opens_the_folder` and `a_search_location_divider_sizes_the_column` pass)
- [x] **A3:** A GPUI test hovers a search result's `location:` cell and asserts the `tooltip-card` is drawn; existing search/selection tests stay green; no locale files change.

## Out of Scope

- Changing the Location column width or its start-ellipsis, showing the file name inside the tooltip, tooltips for other cells (Name/Modified/Size) or the path bar, and clipboard actions on the tooltip.
