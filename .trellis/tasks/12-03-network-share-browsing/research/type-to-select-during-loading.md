# Type-to-Select During Slow Loading

## Clarified User Workflow

The working parent is a mapped network path, `Y:\(勿删)DRILL\A2-DRILL\NEW-yizuan`, with many numeric folders such as `30267`, `30268`, `30272`, and `30276`. The user focuses the list by clicking its blank area, then types a number to locate and select a folder. This is not a search-box or recursive-search request. The accepted cache-first approach must make this keyboard workflow usable, not merely draw earlier rows.

## Verified Behavior

- `crates/app/src/explorer_view.rs:2120-2162`: the file-list container keeps list focus and registers the key handler even while its child body represents loading. Blank-area left click focuses the list.
- `crates/app/src/explorer.rs:4355-4415`: `on_list_key_down` accepts printable, unmodified keys only with list focus, excluding active search/filter modes and preview shortcuts. It obtains `self.view()` before feeding the input to `TypeAhead`. If no model/view exists, it returns without buffering the text.
- `crates/app/src/explorer.rs:2940-2955`: `view()` returns the existing model's entries (or filtered/expanded rows); it does not ensure that model belongs to the pending navigation. While a different folder is loading, matching can therefore use the previous folder's entries unless explicitly guarded.
- `crates/core/src/typeahead.rs:14-46`: input accumulates a lowercase prefix. A pause longer than 1,000 ms makes the NEXT input begin a new prefix. It does not schedule expiration or automatically retry. Repeated identical characters cycle matching entries; other prefixes search from the current cursor inclusively with wraparound.
- `crates/core/src/typeahead.rs:65-74`: only entries already present can match. An empty list yields no match.
- `crates/app/src/explorer.rs:4407-4413`: selection happens immediately and only when that key event finds a matching entry. `crates/app/src/explorer.rs:2407-2463,2716-2722` publishes later snapshots and updates cursor/sort/filter, but does not retry an unmatched type-ahead.
- `crates/app/src/explorer.rs:1790`: starting navigation resets type-ahead. `:2726-2777` commits the first snapshot and can reset selection for a non-refresh navigation. Any queued intent must survive that commit for its own generation, but not the next navigation.
- `crates/app/src/explorer.rs:3525-3548`: `select_index` is the existing selection/reveal/scroll operation; reusing it preserves collapsed-section reveal and view-specific scrolling. Ordinary keyboard arrows also use this selection path, so a new cancellation mechanism must distinguish manual selection from automatic retry instead of blindly cancelling in every selection call.
- `crates/app/src/explorer.rs:3924-3939`: Escape currently clears filter/selection; queued retry must be cancelled as well to prevent a later snapshot resurrecting the selection.

## Technical Implications

1. Do not claim that the list is globally disabled until enumeration completes: the concrete defect is input lost before a model exists and no retry when an absent target arrives. Cached and partial entries already support immediate matching.
2. Keep keystroke grouping timeout separate from the lifetime of a pending selection. Merely increasing the existing 1-second timeout does not trigger retry, and changes established typing behavior.
3. Bind an unmatched pending prefix to the requested directory/generation. Match against an empty list before the first matching-generation snapshot, never against the previous directory. Re-evaluate on accepted cached/partial/final snapshots without synthesizing a new keystroke or advancing repeated-character cycling again.
4. Retry only while the user's intent is still current. Stop after a successful match, a final no-match/failure, navigation, a newer prefix, Escape, mouse/manual selection, or entering another input workflow. Preserve normal quick-preview, filtering, rename, modifier, and repeat-cycle semantics.
5. No cache and no target returned by the server means immediate guaranteed selection is impossible using enumeration alone. The intended improvement is: never force retyping, select at the first matching batch, and use a durable last-complete snapshot on repeat/restart. Do not silently invent target rows or add per-keystroke SMB probes.

## Tests to Add Later

- More than 7,000 numeric child folders; type `30272` into the file list and verify selection/reveal before final enumeration on a cached snapshot.
- Type before any snapshot/model; release a later matching batch and verify selection without retyping.
- First partial snapshot lacks the full numeric prefix, later partial snapshot includes it; the original 1-second grouping timeout has elapsed but no new user action occurred.
- Pending new-directory navigation while the old directory contains a matching number must not select the old entry.
- Final fresh snapshot preserves the selected existing folder; removes a stale cached selection if the target is now gone.
- Arrow/mouse selection, Escape, rename/search/path input, new navigation and a new typed prefix supersede the pending intent; late results cannot move selection afterward.
- No final match and listing error terminate retry; no deferred match against unrelated future watcher changes.
- Existing prefix/cycle/space/expanded-row behavior remains covered by `crates/core/src/typeahead.rs:89-103`, `crates/app/src/tests.rs:1611-1659,7148`, and view-selection tests around `crates/app/src/tests_views.rs:1043`.

## Measurement Boundary

This source inspection proves a missing input/retry path but does not measure the user's network throughput or guarantee that a cold, never-cached target will arrive before the last batch. Track time to usable type-to-select separately from time to complete enumeration.
