# Quick Look text: selection, copy, find and in-place editing

## Goal

Spacebar Quick Look on a `.txt` / code file is a read-only scroll today: no caret, nothing can be
selected or copied, there is no find, and nothing can be changed without opening another program.
Make the text preview behave like a small editor: select with the mouse or keyboard, copy, find,
edit in place, and save — without leaving Quick Look.

## Requirements

### Selection and copy (read-only and editing)

- Press and drag over the text selects characters, across wrapped rows and lines; the highlight
  follows the same colours as the text boxes (`theme::text_selection()`).
- Double-click selects the word under the pointer, triple-click the whole line; Shift+click extends
  the selection from where it started.
- Shift+arrows / Shift+Home / Shift+End extend; Ctrl+A selects the whole text.
- Ctrl+C copies the selection as text (lines joined with CRLF, trailing line break not doubled), and
  only the selection — the list's file copy keeps working when nothing is selected.
- Esc clears a selection first; the next Esc closes Quick Look as before (same order as a PDF's
  selection).
- A click on the text moves the caret there in edit mode and starts a selection in read-only mode.

### Find

- Ctrl+F over a text preview opens a find bar floating over the stage, like the PDF one: query box,
  `n / m`, previous/next, Esc closes and clears the matches.
- Every hit is highlighted on the visible text; the current hit is selected and scrolled into view.
- Enter / Shift+Enter and the arrows step through hits, wrapping.
- Hits are found in the whole file, also the parts only read on demand or not loaded yet.

### Editing

- Ctrl+E (and a footer hint) turns the preview into an editor; the caret is placed where the user
  last clicked or at the start of the selection.
- Typing (including IME composition), Enter, Backspace, Delete, Tab (four spaces), arrows, Home /
  End, Page Up / Page Down, Ctrl+A / C / X / V / Z / Y all work on the buffer.
- Changes are kept in memory; the header shows the file as modified (a dot beside the encoding, and
  the footer shows "Ctrl+S 保存").
- Ctrl+S writes the file in place on a background thread, in the file's original encoding
  (UTF-8 with/without BOM, UTF-16 LE/BE with/without BOM, ANSI) and line endings (CRLF or LF),
  keeping a trailing newline if the file had one. A toast says 已保存, or the write error.
- Esc leaves edit mode but keeps the buffer, so the user can go back and save; closing Quick Look
  while the buffer has unsaved changes asks before discarding them.
- Editing is offered for files up to 4 MiB and local files only; a larger file or one that can't be
  read whole stays in the read-only preview with a toast saying why.
- Ctrl+F inside edit mode searches the buffer as it is being edited.

## Acceptance Criteria

- [ ] Dragging over three lines and pressing Ctrl+C puts exactly those lines on the clipboard; the
      clipboard is untouched when there is no selection.
- [ ] Ctrl+A selects the whole file; Esc clears it before closing the preview.
- [ ] Ctrl+F on a 4000-line file finds every hit, Enter steps through them, the stage scrolls to the
      current hit, Esc closes the bar and removes the highlights.
- [ ] Ctrl+E on a small file lets the user type, Enter and Backspace; Ctrl+Z restores the previous
      state and Ctrl+Y redoes it; Ctrl+S writes the expected bytes (encoding, BOM and CRLF kept) and
      clears the modified mark.
- [ ] Esc leaves edit mode; closing Quick Look with unsaved changes asks to discard; cancelling
      keeps the preview open with the buffer intact.
- [ ] A file over the editing limit and a file that can't be written report why and stay read-only.
- [ ] `tests_quick_look`, `tests_preview_text`, `tests_preview_video` and the new text-editing tests
      pass; `cargo fmt --check` clean; the touched files add no clippy warnings.

## Out of Scope

- Multiple cursors, column selection, auto-indent, syntax-aware edits, autosave.
- Editing files above 4 MiB, remote (SFTP / WebDAV) files, and the `.gz` inner text.
- Word-wrap switching, a minimap, or a full settings page for the editor.
