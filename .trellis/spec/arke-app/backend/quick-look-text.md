# Quick Look Text: Selection, Find, and In-Place Editing

> How the Quick Look card lets a text or code file be read with a caret, searched, edited and
> saved, without leaving the file list.

## Where the code lives

- `crates/app/src/explorer_text.rs` — the `TextDoc` document (head, background blocks, line index),
  and for this feature: `TextPos`/`TextSel`/`TextHit`, the `EditBuffer` with undo, `find_in_lines`,
  `CopyJob`/`FindJob`/`save_in_background`.
- `crates/app/src/explorer_preview.rs` — `TextDecor` (selection, find hits, caret) drawn per row by
  `line_row`, the mouse handlers, the find bar, and every `Explorer::text_*` method.
- `crates/app/src/explorer.rs` — the `TextEdit`/`TextSave`/`TextUndo`/`TextRedo` actions, their
  bindings, and the action handlers that hand a key to the editor first.

## State

- The selection (`look_text_sel`) and its drag anchor (`look_text_drag`) live on `Explorer`, in
  text positions (line, byte column). Selections are allowed while reading, like the PDF's.
- The edit buffer lives **inside the document** (`TextDoc::edit`), so Quick Look and the details
  pane share one rendered document: `code_view` reads the buffer when one exists, and nothing else
  changes. `look_text_edit` only says whether the caret takes keys.
- The find bar state (`TextFind`) holds the input entity, the hits, the current hit and the scan id
  its results must carry.

## Keys

| Key | Reading | Editing |
|-----|---------|---------|
| Arrow keys, Home/End, Page Up/Down | list cursor, as before | move the caret (Shift extends) |
| Ctrl+Left/Right, Ctrl+Home/End | — | word / text jumps (Shift extends) |
| Ctrl+A | select the text | select the text |
| Ctrl+C | copy the selection (never the file) | copy |
| Ctrl+F | find in the text | find in the buffer |
| Ctrl+E | edit in place | stop typing (the buffer stays) |
| Ctrl+S | — | write the file back |
| Ctrl+Z / Ctrl+Y | file-op undo, as before | undo / redo |
| Ctrl+V | paste files, as before | paste text |
| Delete | delete files, as before | delete the selection or the next character |
| Backspace | go up, as before | delete the previous character (Ctrl: word) |
| Enter | open, as before | new line |
| Esc | clear the selection, then close | leave the caret first |

Bound keys reach the action handlers, which call the text method first and fall back to the list
behavior; unbound keys (Shift+arrows, Delete, typed characters) arrive in `on_list_key_down`,
which hands everything to `text_key_edit` while editing.

## Typing and IME

Typed characters and IME compositions (Chinese, Japanese, Korean) are not key presses: the platform
sends them through `gpui::EntityInputHandler`. `Explorer` implements it for Quick Look
(`explorer_preview.rs`), and the text body registers itself in a `canvas` element's **paint**
callback (GPUI's `Window::handle_input` asserts it is paint time) while the editor is open. The
trait maps UTF-16 ranges onto `TextPos` with `TextDoc::utf16_len`/`pos_to_utf16`/`utf16_to_pos`; a
composition is kept as `text_marked`, and its next update replaces only that range, so pinyin never
replaces committed text or the selection by mistake. The find bar has its own field and registers
its own handler, so `text_can_type` turns the editor's registration off while the bar is open.

## Limits and guards

- Files up to 4 MiB (`EDIT_MAX`) are editable; longer local files are read whole in the background
  first (`EditJob`), and remote files, cut reads and non-text previews refuse with a toast.
- Saving keeps the file's encoding (UTF-8 ± BOM, UTF-16 LE/BE ± BOM, else the ANSI code page) and
  its line endings, and writes on a background thread through `Fs::write`.
- Unsaved text blocks closing: Esc, the hints and Space ask through `ConfirmAction::DiscardTextEdit`;
  navigating away keeps the card up with a "save first" notice.

## Tests

`crates/app/src/tests_quick_look_text.rs` covers Ctrl+A + Ctrl+C, dragging a selection, find with
Enter stepping, Ctrl+E typing + Ctrl+S bytes on disk, Delete + undo/redo, the close guard, an IME
composition (marked text replaces the selection, commits, saves), and the find bar taking the input
while it is open.
