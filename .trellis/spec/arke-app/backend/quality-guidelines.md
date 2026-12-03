# Quality Guidelines

## 1. Scope / Trigger

Deferred list-focused type-to-select crosses input, navigation, asynchronous listing and cached freshness state. These rules cover Explorer and its directory-service consumers; they do not replace the project's general Rust checks.

## 2. Signatures

- `TypeAhead::push`: consume real input and update the one-second grouping clock.
- `TypeAhead::find`: immutable matching for a retry; do not synthesize another key.
- `PendingTypeAhead { generation, path, matching, anchor }`: one Explorer-owned intent; anchor is an entry name, not a mutable row index.
- `Explorer::cancel_typeahead`: clear both deferred intent and grouped input at superseding action entry points.
- `IoEvent::Listing { generation, path, cached, complete, .. }` and `IoEvent::ListFailed { generation, path, kind, cache, .. }`: accept only the relevant service/generation.

## 3. Contracts

- Before the requested folder has a model, accumulate input against an empty target; never match the previous folder still visible during navigation.
- Retry after accepted snapshot content maintenance. Resolve the name anchor in the new sorted view, then use ordinary selection/reveal/scroll behavior.
- Successful retry clears only deferred intent. Final no-match or failure terminates retry. The grouping timeout is checked on new input, not a timer that expires unresolved intent.
- Cancel at manual arrow/Home/End/Page, mouse press, Escape, menu, rename, paste, preview-step, tree expansion, search/filter/path-focus, explicit navigation/refresh and external-selection entry points, even if no row exists. File-operation follow-up selection also supersedes pending input.
- An automatic same-target rescan may transfer a still-owned intent to the new generation. Explicit F5/navigation must not.
- Cache-hit fresh partials are suppressed to retain the full previous view; a target absent from cache becomes eligible on the final fresh snapshot. A cold visit can match in a partial batch.
- Main, expanded-tree and parent-column services share the production `Arc<NetworkCache>`. Tests default to isolated memory-only stores; persistence tests inject a temporary store before initial navigation.
- Cached contents must visibly distinguish refreshing, offline and generic refresh failure. Retain failures keep previous rows; Discard removes only matching cached contents, preserving a usable error/retry/login state.
- Production cache location is `%LOCALAPPDATA%\\Arke\\network-dirs`. Do not persist input, selection or user credentials; no UI-thread cache reads/flushes.

## 4. Validation & Error Matrix

| Event/action | Required outcome |
| --- | --- |
| Target appears in cached/partial listing | Select and reveal before live completion |
| No target yet, listing incomplete | Retain intent without changing its grouping clock |
| Old-folder duplicate during new navigation | Never select that duplicate |
| Final list lacks target or listing fails | Clear intent; later data cannot revive it |
| User changes selection/workflow | Cancel before any early return |
| Fresh list reorders cached rows | Preserve selection by name, not index |
| Cached selected item disappears | Remove selection after verified fresh completion |
| Cached empty parent view | Show stale-state notice, not an endless loading state |

## 5. Good / Base / Bad Cases

- Good: type `30272` before any snapshot, publish a matching partial after more than one second, select without another key.
- Base: complete local listing preserves existing prefix/case matching, repeated-character cycling and space-preview behavior.
- Bad: retry against an old folder or keep retrying after a manual action, causing a late network response to steal selection.

## 6. Tests Required

- `tests_network_browsing.rs`: gated 7,001-entry initial/partial/final snapshots; delayed matching; old-folder isolation; cached-to-live selection by name; terminal/no-match handling; cancellation even with no selected row; automatic rescan transfer; reopened disk store selection before delayed live completion.
- Exercise actual GPUI menu/paste/Quick Look input paths, not only calls to the cancellation helper. Gate operation completion to verify that follow-up selection supersedes pending input.
- `tests_columns::network_secondary_views`: expanded-tree/parent-column cache labels, Retain/Discard, empty cached views, final replacement and manual secondary-view cancellation.
- Native desktop checks use an isolated APPDATA/LOCALAPPDATA profile and temporary fixtures with `ARKE_NO_FOLDER_HANDLER=1` and `--no-resident`; never interfere with the user's existing app processes.
- Compare full-suite failures with an untouched same-environment baseline, rerunning suspects individually. DLL/global-state tests may require process isolation. Report missing nextest/live-share access instead of claiming unverified success.

## 7. Wrong vs Correct

Wrong: retry by calling `typeahead.input(prefix, ...)` or clearing typeahead unconditionally inside `select_index`.

Correct: accumulate only actual keys with `push`, retry with immutable `find`, and cancel at superseding action entry points. Selection remains reusable for automatic reveal without erasing the input grouping state.
