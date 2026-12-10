# Design: Quick Look text selection, copy, find, editing

## Where state lives

`PreviewBody::Text { doc, encoding, inner }` keeps the document (`TextDoc`, shared with the side
pane). Interaction state goes to `Explorer`, not the body: `look_text_sel: Option<TextSel>` (anchor
and head as `(line, byte col)`), `look_text_drag: Option<TextSel-ish anchor + click count>`,
`text_find: Option<TextFind>` (input entity, query, hits, current), and `look_text_edit: bool`.

The edit buffer itself lives inside `TextDoc` (`RefCell<Option<EditBuffer>>`), because both Quick
Look and the side pane draw the same document and must show the same (edited) lines. `count`,
`line`, `len_of` and `want` answer from the buffer while it exists; the block reader is idle then.

## Editable buffer

```rust
struct EditBuffer {
    lines: Vec<CodeLine>,       // whole file, no line breaks inside
    undo: Vec<EditStep>,        // inverse byte-range edits, plus redo
    redo: Vec<EditStep>,
    dirty: bool,
    encoding: TextEncoding,
    bom: bool,
    crlf: bool,                 // saved with \r\n
    trailing_newline: bool,
}
struct EditStep { at: TextPos, removed: String, inserted: String }
```

An edit is a replacement of `(line,col)..(line,col)` with a string; it splits on `\n`, merges into
`lines`, and drops the highlights of the lines it touched (re-highlighting one line without the
carry is not worth it in a preview). Undo applies the inverse replacement; capped at 200 steps.

Entering edit mode reads the whole file (`Fs::read`, 4 MiB cap) on a background thread and sends
`TextUpdate::EditReady`. Files without a `TextSource` (≤ 64 KiB) are already whole in the head and
become editable at once. IME composition and typed text go through `EntityInputHandler` on
`Explorer`, registered from a `canvas` overlay's paint callback while the editor is open
(`Window::handle_input` only accepts paint time); the find bar registers its own field instead.

Saving: `TextDoc::edit_bytes()` joins the lines with the original EOL, appends the trailing newline
when the file had one, encodes per `TextEncoding` (UTF-8/UTF-16 LE/BE incl. BOM; ANSI via
`Shell::encode_ansi`), and `Fs::write` runs on a background thread. `AppEvent::TextSaved` clears the
dirty flag or reports the error as a toast.

## Rendering

`code_view` already lays out only the visible rows. `line_row` gains an optional selection overlay:
a `canvas` placed first in the row that shapes the line at the row's text width
(`TextSystem::shape_text`, same font, size and wrap width as the div) and paints
`theme::text_selection()` quads for the selected ranges, plus fainter quads for find hits, and the
caret (`theme::signal()`, 1.5 px) when editing. `WrappedLineLayout::position_for_index` gives the
wrapped x/y of a byte offset, `closest_index_for_position` maps a click back to an offset.

Hit testing and jumps need the line under a row: `TextLayout` gets `line_at_row` (same run scan as
`plan`) and `row_of_line`; the stage captures its bounds in a `Rc<Cell<Bounds>>` so mouse events can
be localised to content coordinates (`bounds + ScrollHandle::offset`).

## Keys and focus

Quick Look keeps the list's focus (as today). Handlers check `look_text_*` before doing their list
work:

- `on_list_key_down` (typeahead): while editing, stop propagation so the character reaches the IME
  handler; space closes the preview only when not editing.
- Actions: `SelectPrev/Next/PageUp/PageDown/First/Last`, `Extend*`, `MoveLeft/MoveRight`,
  `OpenSelected` (Enter), `GoUp` (Backspace), delete/copy/cut/select-all, `FocusFilter` (Ctrl+F),
  `Escape`, and new `TextEdit` (Ctrl+E), `TextSave` (Ctrl+S), `TextUndo` (Ctrl+Z), `TextRedo` (Ctrl+Y)
  bound in the `FileList` context. Each routes to the text when the preview is text; otherwise it
  does what it did.

## Find

`Ctrl+F` opens `TextFind` with a `TextInput` (same pattern as the PDF find bar). Editing: scan the
buffer in memory. Read-only: a `FindJob` thread indexes/reads the file with `read_lines` block by
block (cancelled when the query changes or the preview closes) and reports capped hits
(`line, start, end`). The current hit becomes the selection and `scroll_to` brings its row into view.

## Tests

`tests_quick_look_text.rs` with `FakeFs`: drag/select/copy, Ctrl+A, Esc order, find hits and
stepping, edit typing/Enter/Backspace/undo, save bytes (UTF-8 BOM and CRLF cases), the size cap and
the close guard. Existing `preview_text`, `quick_look` and `preview_video` suites stay green.
