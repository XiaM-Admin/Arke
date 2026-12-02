# Technical Design — Computer search tab

## 1. Approach

A normal folder-backed tab carries a session-only `computer_page` flag on its Explorer.
The Explorer supplies the existing search UI and backend pipeline. The Workspace owns
creation, activation and the per-window singleton. A split tab's title follows its
active pane.

```text
[ Projects ] [ 整机搜索 × ]
               [ report                 ]
               [ Index status / controls ]
               [ Filters ] [ Contents   ]
               [ Results                ]
```

## 2. Explorer

- Add `computer_page: bool` and `is_computer_page()`. `tab_title()` returns
  `t!("tab.computer_search")` when the flag is set. The existing window title uses
  that title and adds ` - Arke` while the search pane is visible.
- Separate user scope selection from local scope execution. Route the scope chip,
  keyboard selection and activation in the scope row, widen buttons and Ctrl+K through
  the user request path. When a normal pane requests Computer, emit
  `ExplorerEvent::ComputerSearch { text: self.query.clone() }` and return before changing
  scope or starting a backend query. The scope executor `set_scope` remains available
  for local execution and existing direct Explorer tests. Preserve normal behavior
  for the other scopes and Ctrl+K focus within the search pane.
- In a computer page, keep the scope fixed to Computer. Scope-changing shortcuts
  still focus the box. Hide the folder-result context menu's “Search in this folder”
  action in this pane and guard its handler before it mutates `search_in` or the
  panel cursor (`explorer_menu.rs:2048`, `explorer_scope.rs:290`).
- Use one Explorer initialization path for new and moved search panes. Set the flag,
  seed the input and internal query, then enter Computer scope so the initial query
  runs once with the supplied text. Keep focus separate from initialization so moving
  a split tab can restore its active side. Updating a reused pane uses the existing
  query write path. The empty-query reuse path focuses the box without rewriting text.
- Both Esc paths call `reset_filter`. In a search pane, clear the box and internal query
  and explicitly call `on_query_changed`. `TextInput::set_text` only notifies
  (`text_input.rs:289`). The existing `run_global` empty-query branch invalidates the
  previous serial, drops the pending task and clears results and selection
  (`explorer_scope.rs:580`). Existing backend status cards keep render precedence.
- Clear the flag before the normal filter reset in non-Refresh `go_to`. Refresh
  keeps the search page and reruns the query. Pinned navigation continues through
  `LockedNav` when the existing rules require a new tab.
- In `explorer_scope.rs`, omit both the scope row drawn by `render_scope_strip` and
  its entry in `panel_rows`. Use the first visible control when entering the panel
  by keyboard or recovering from a missing cursor item. Keep index status, controls,
  filters and Contents. Hide only the widen buttons in the no-match card.

## 3. Workspace and tab movement

1. **Resolve request.** In `on_explorer_event`, use the emitting pane and its current
   tab index. The existing `locate` guard handles a pane that no longer belongs to the
   window. Handle the event directly. This repository's GPUI queues `Effect::Emit` and
   flushes it at the end of the update
   (`third_party/gpui-pre/src/app/context.rs:739`, `third_party/gpui-pre/src/app.rs:2148`).
   Ctrl+K over a workspace page keeps using `page_key` to make the page step aside.
2. **Open or reuse.** Scan all panes for `is_computer_page()`. If found, activate
   its tab and side, use `drop_shown_page()` to dismiss any overlay on that pane
   while keeping the tab, and apply only non-empty incoming text. Always focus the
   search box. Otherwise open an ordinary tab via `open_tab`, using the source pane's
   displayed folder or the existing home fallback, and request insertion at source+1.
   `insert_tab` clamps that position after the pinned group
   (`workspace.rs:1997`). Initialize and focus the new search pane.
3. **Finish at the source.** For a UI event, clear the original folder pane's filter
   via the existing reset path after opening or reusing the search pane. For
   `Workspace::search_computer`, keep the existing source `drop_shown_page()` and use
   the CLI text with the same destination flow. The source folder pane keeps its query
   and scope since the CLI text did not come from that pane.
4. **Folder reuse.** `tab_showing` excludes search panes while still considering their
   normal siblings. This preserves folder lookup and external “show in folder” behavior.
5. **Move across windows.** `MovedTab` currently snapshots folders and histories and
   rebuilds panes in the destination (`workspace_tabmove.rs:336`, `:400`). Carry the
   optional search query per pane, where `Some("")` represents an empty search page.
   Restore it through the shared initialization path in `apply_moved`, then retain the
   existing split, active side, pin and focus handling. Recompute results rather than
   carrying backend tasks. Before adoption changes either window, reject a move if
   both have a search pane. Report adoption success to the drop handler and detach
   the source only after success. The tear-off path uses the same restoration.

## 4. Compatibility and validation

- The locale key `tab.computer_search` has all seven existing locales with wording
  from PRD R4.
- Session restore and duplicate-tab behavior use the backing folder. The movement
  snapshot is in memory and independent of session persistence.
- Verify UI entry dispatch, source cleanup, search pane reuse and focus under an
  overlay, pinned placement, the visible keyboard path, Esc with a pending response,
  result navigation, folder lookup during an active search, and both cross-window
  move outcomes. Smoke-test real Everything status transitions and `arke.exe --search`.
- Rollback is a code revert. The task has no settings or session migration.
