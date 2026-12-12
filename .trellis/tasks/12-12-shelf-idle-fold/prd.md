# Shelf idle lock folds its sidebar group

## Goal

When the idle auto-lock seals the shelf, collapse the shelf's sidebar group to its heading in every window instead of leaving the locked placeholder open.

## Requirements

- The idle auto-lock (Settings › Files › Shelf, 3/7/10/30 minutes) is the only trigger: once it seals an open shelf, the group folds to its heading — item rows, the actions, and the "locked" padlock row all go away.
- The heading (Shelf row) stays in place with its lock tooltip and menu, so the way back in is unchanged: a click (or the configured double/triple-click gesture) still opens it, now on the padlock row.
- The chevron turns as if the row had been clicked shut (the existing shelf cue, no new animation).
- A manual "Lock now" (context menu) is an explicit click on the row: it keeps the group open on the padlock row, as today. Setting, changing or removing the password, startup-sealed shelves, and unlock leave the open/closed state alone.
- Every window folds: the shelf store is app-wide; a window opened after the seal starts folded anyway.
- Folding ends a pending shelf-item click wait, like any close.

## Acceptance Criteria

- [ ] With a password, idle locking set, shelf unlocked and its group open, the timer firing folds the group: heading still drawn, no item row and no `shelf-locked` row.
- [ ] Clicking the folded heading afterwards opens it on the padlock row (the way in still works).
- [ ] "Lock now" while the group is open leaves the padlock row in sight.
- [ ] `cargo test -p arke-app` (shelf lock tests included) and `cargo clippy -p arke-app --all-targets` pass.

## Notes

- Lightweight task: PRD only. No new setting, no new stored state.
