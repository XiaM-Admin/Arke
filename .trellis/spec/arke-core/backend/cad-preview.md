# CAD Drawing Compilation (DWG/DXF)

> How `crates/core/src/cad.rs` turns a DWG/DXF into flat geometry the preview can draw.

## Dependency

- `acadrust = "=0.6.9"` with `default-features = false`: pure-Rust DXF/DWG reader (MPL-2.0),
  parsing only. The `render` (wgpu) and `parallel` (rayon) features stay off — the preview
  thread reads one file at a time and rendering belongs to the app.
- The version is pinned; `acadrust` is 0.x and its API moves between releases.

## Contract

`parse(bytes, extension) -> Result<Drawing, CadError>`

- `Drawing { version, extents: Option<Extents>, root: Vec<Item>, blocks: Vec<Block>,
  skipped, truncated }`, all coordinates in drawing units (y up).
- `Item::Path { points, ink, fill }` — stroke, or fill when `fill` (SOLID). One point means a
  POINT entity; the app draws it as a small cross.
- `Item::Text { origin, u, v, text, anchor, baseline, ink }` — `origin` on the baseline, `u`
  along it (height and width factor applied), `v` up; anchors 0/1/2 and 0/1/2/3 as in
  [`Item::Text`].
- `Item::Instance { block, matrix: [a b c d e f] }` — `x' = a·x + c·y + e`.
- Empty model space is `Ok` with `extents: None`; the app shows "nothing".
- Bad bytes are `CadError::Read`; the localized wrapper (`preview.cad_unreadable`) is the app's.

## Behaviour (mirrors what a drawing preview needs)

- Model space only. Hidden layers (`Layer::is_visible`) and invisible entities are skipped;
  layer `"0"` inherits the enclosing block instance's layer; `ByLayer`/`ByBlock` resolve to the
  inherited colour, other colours use `Color::rgb()` (near-white defaults are mapped to ink by
  the app, not here).
- Blocks are compiled once per `(handle, layer, ink, projection)` and referenced by
  `Instance`; MINSERT arrays place every point; visible attributes draw; xrefs are skipped;
  cycles and nesting past `MAX_DEPTH = 48` are skipped.
- Tilted inserts bake their z projection into the definition and keep the XY linear part on
  the instance.
- Entities without a dedicated arm go through `EntityType::flatten()`; splines and helices
  become polylines; arcs/ellipses are sampled (`ARC_SEGMENTS = 96` per full turn).
- `MTEXT` is exploded with acadrust's own layout (`EntityType::explode`), which splits `\P`
  paragraphs, wraps at the reference width and places each line from the attachment point. Each
  line becomes its own `Item::Text`, so line breaks, the vertical column of a one-character-
  per-line label and the attachment's alignment survive instead of collapsing to one line.
  `TEXT` keeps its rotation (`u`/`v`), which the SVG writer turns into the glyph angle.
- Budgets stop pathological files without erroring: `MAX_POINTS = 500_000`,
  `MAX_TEXTS = 20_000`, `MAX_BLOCKS = 1024`; hitting one sets `truncated`.

## Tests

- Inline R12 ASCII DXF fixture: layer table with an off layer (`62 = -1`), a `CHAIR` block,
  line/text/insert; asserts hidden-layer skipping, block dedup, extents.
- `mtext_keeps_its_line_breaks_and_column`: a four-paragraph MTEXT comes out as four `Text`
  items, one height below the top-left insertion and 5/3 height apart, bounds to the last line.
- `rotated_text_keeps_its_direction`: a 90° `TEXT` has `u` up the page and `v` to the left.
- DWG roundtrip: the fixture parses as DXF, `DwgWriter::write_to_file` writes it, the result
  parses back with the same compiled shape.
- `worth_reading` must stay `false` for `FileKind::Cad` (binary drawings are not content
  searched).
