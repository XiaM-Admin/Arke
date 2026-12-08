# Quick Look 剧场模式拖动窗口

## Goal

In Quick Look's theater mode (the card fills the window, title bar kept), let the user move the window by dragging the preview's title bar, so the window can be put on another screen or moved aside without leaving theater first.

## Background

- User request: "需求：空格预览中的剧场模式支持用户可以拖动窗口的位置" (2026-12-08).
- Quick Look is an in-window overlay. Its veil covers the whole window, Arke's own top bar included, so the top bar's caption drag areas cannot be reached while Quick Look is open.
- In `LookMode::Theater` the card is the whole viewport; the only chrome left is the Quick Look header (`ql-header`), which today cannot drag the window. Normal mode keeps a floating card inside the window; fullscreen cannot be moved at all.
- Theater is entered from a video (T, the theater button, or a double click on the picture) and outlives the item it was entered on, so the drag must follow the mode rather than the media kind.

## Requirements

- **R1 — Drag in theater:** In `LookMode::Theater`, a left drag that starts on the header's icon/name area moves the window, like the normal title bar's drag areas. The system caption behaviours that come with such an area apply: double click maximizes/restores, and so on.
- **R2 — Buttons keep their clicks:** The header's actions (Open, Open with, Show in folder, Close) stay outside the drag area; pressing a button never moves the window and the button still works.
- **R3 — Other modes unchanged:** In `LookMode::Normal` and `LookMode::Fullscreen` the header is not a caption area; pressing it behaves exactly as today.
- **R4 — No new state:** No setting, persistence, or shortcut. The ability follows `LookMode`; closing Quick Look or leaving theater removes it.
- **R5 — Everything else unchanged:** Layout, hover tooltips, the item name/meta, keyboard handling, and the existing theater/fullscreen entry points stay as they are.

## Acceptance Criteria

- **AC1:** With a non-maximized window in theater, a left press-and-drag starting on the header's icon/name area moves the window; the same gesture starting on an action button does not move it and that button still acts.
- **AC2:** In theater, a double click on the drag area maximizes the window, and another restores it (the platform's caption behaviour).
- **AC3:** In normal mode (and fullscreen), the header is not a caption area; no drag starts there.
- **AC4:** A GPUI test pins the drag area to theater only and to the header's middle, and the existing preview tests keep passing.

## Notes

- `WindowControlArea::Drag` is the app's existing caption mechanism (`explorer_topbar::title_drag`, `properties::title_bar`); it must sit on a sibling of the buttons, never on their ancestor, because the platform returns the first control area under the pointer.
- Automated tests cannot move the OS window; a native run checks the move, while the test checks the area's presence/absence and that buttons stay clickable.
