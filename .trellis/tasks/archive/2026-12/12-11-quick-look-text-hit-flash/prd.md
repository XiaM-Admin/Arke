# Quick Look text selection paint and scroll

## Goal

Fix two Quick Look text-preview bugs: selection and caret painting in the wrong place (invisible, reported in dark mode), and clicking inside scrolled text jumping the view back to the top.

## Requirements

- Paint selection quads, find-hit quads and the caret in window coordinates, offset by the text view's window bounds, so they land over the rendered glyphs instead of the window origin.
- Map a mouse position to a text position using the scroll offset with the correct sign: `ScrollHandle::offset()` is negative when scrolled down, so content coordinates subtract it.
- Reveal the caret/selection using `ScrollHandle::max_offset()`, not the Quick Look stage height, so the scroll target is not clamped to zero.
- Keep the existing selection color and theme behavior; this is a geometry bug, not a palette bug.
- Add regressions that fail on the old code: selection decor must be inside the text view's window bounds, and clicking a line while scrolled must select that line without resetting the scroll to the top.

## Acceptance Criteria

- [ ] Selecting text in Quick Look paints the highlight over the selected glyphs in both light and dark themes.
- [ ] The caret is visible at the clicked/edited position, including in dark mode.
- [ ] Clicking a line after scrolling selects the line under the pointer and leaves the scroll position where it was.
- [ ] `cargo test -p arke-app --bin arke quick_look_text::` passes.
- [ ] `cargo check -p arke-app` and `cargo build -p arke-app` pass.

## Notes

- Scope is the Quick Look text editor (`explorer_text.rs` decor/positioning and `explorer_preview.rs` reveal). The separate footer wording issue (`Enter 打开` shown in edit mode) is out of scope.
