# Quick Look image copy to clipboard

## Goal

Let a right-click on a picture in Quick Look copy the picture itself (not just its file path or
file object) to the Windows clipboard, so pressing Ctrl+V in Excel inserts it as a picture.

## Background

Explorer's Ctrl+C on an image file puts a file drop on the clipboard (CF_HDROP). Excel's paste
does not turn that into a picture: it needs a bitmap (CF_DIB/CF_BITMAP) or an image format it
understands. Arke's Quick Look is the natural place to offer "copy the picture" — the user is
already looking at it — and it is the app's own surface, so no external helper program is needed.

## Requirements

- A right-click anywhere on a picture in Quick Look opens a small context menu at the pointer with
  one row, `复制` (Copy). The menu looks and behaves like Arke's other menus (overlay background,
  menu shadow, rounded, one highlighted row for the keyboard, click-away closes it).
- Choosing Copy puts the picture currently shown on the clipboard:
  - as a registered `PNG` format, and
  - as a Windows `CF_DIB` bitmap, so Excel and other programs that only paste DIBs get an image.
  - the DIB is 24-bit, alpha flattened onto white (the way the app's other DIB uses look), and the
    PNG keeps the alpha channel.
- The copied picture is the one on the stage: the decoded preview (up to 1600 px on the long side),
  after EXIF orientation and any manual rotate the user did in Quick Look. It is not the file's
  original bytes, so what is copied is what is seen.
- The menu closes on a click outside it, on Esc, and on a right-click elsewhere; Quick Look stays
  open, and the list's selection and scroll do not change.
- Esc closes the menu first and Quick Look second.
- The menu is offered for image previews only. Videos keep their speed menu; PDF, text, office and
  empty previews get no Copy menu.
- The menu closes when Quick Look closes, when the previewed item changes, and when another menu
  takes over.
- The row is localized in all seven languages Arke ships (`preview.copy_image`).

## Non-goals

- No Ctrl+C shortcut inside Quick Look (Ctrl+C keeps copying the file, as in the list).
- No "copy path"/"copy file" rows in this menu.
- No change to the side preview pane (no menu there).
- No external helper program, no shell extension, no clipboard monitor.

## Acceptance Criteria

- [ ] In Arke, right-click a `.png`/`.jpg` in Quick Look: a one-row `复制` menu appears at the
      pointer.
- [ ] Clicking `复制` (or Enter with the row highlighted) leaves a clipboard item whose image is a
      PNG of the previewed picture; pasting into Excel 365 inserts a picture (verified by hand).
- [ ] `CF_DIB` is on the clipboard alongside `PNG`: a consumer that reads only DIB (Excel's
      `Worksheet.Paste`) gets a bitmap of the same picture.
- [ ] Esc with the menu open closes only the menu; a second Esc closes Quick Look.
- [ ] Right-click on a video still opens the speed menu; right-click on a PDF/text preview does
      nothing new.
- [ ] `cargo fmt --check`, `cargo clippy -p arke --all-targets`, and the new/related
      `cargo test -p arke` cases pass.

## Notes

- Keep `prd.md` focused on requirements, constraints, and acceptance criteria.
- Verified earlier for this request: Excel only pastes an image when the clipboard has
  CF_DIB/CF_BITMAP; CF_HDROP alone fails with "cannot paste data".
