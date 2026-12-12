# CAD Quick Look (DWG/DXF)

> How `crates/app/src/explorer_cad.rs` draws `arke_core::cad::Drawing`s in the preview.

## Pipeline

`load()` (`explorer_preview.rs`) sends `FileKind::Cad` to `cad::load_cad`:

1. `size == 0 || size > MAX_THUMBNAIL_SOURCE` (64 MiB) → `Nothing`.
2. `arke_core::cad::parse`; a parse error becomes `PreviewData::Unreadable(
   t!("preview.cad_unreadable", error))`.
3. `drawing_svg` writes the whole scene as one SVG in **pixel space**: long side
   `CAD_IMAGE_SIDE = 2048`, `CAD_PAD = 8` px margin, white `<rect>` paper.
4. GPUI's `SvgRenderer` (usvg/resvg, same as SVG files) rasterizes it at the exact size;
   the result is a plain `PreviewData::Image`, so Quick Look's wheel zoom, pan, rotation and
   the fit/actual-size chip all apply unchanged. `load_full_image` must not try to decode the
   DWG/DXF as a picture (guarded by extension).

## SVG rules

- Coordinates are world→pixels baked up front (`y` flipped), never a group `scale(1,-1)` —
  a flip would mirror text glyphs.
- Block definitions go in `<defs><g id="bN">`; instances are `<use>` with the conjugated
  matrix `to_px ∘ matrix ∘ from_px` (compose/invert helpers in the module).
- Strokes and fills are grouped per colour into one `<path>` each (element count stays
  proportional to colours, not entities); `stroke-width` is in pixels
  (`STROKE_WIDTH = 1.2`); one-point paths draw as a 4 px cross.
- Near-white ink (`min(r,g,b) >= 0xE0`, including ACI 7) becomes `DARK_INK` (`#23262b`) so
  line art reads on the white sheet in both themes; other colours stay.
- Text is one `<text>` per label: `font-size = |v|`, rotation from `u`,
  `scale(|u|/|v|)` for the width factor, `text-anchor` from the horizontal anchor,
  `dominant-baseline` from the vertical one, `font-family="Segoe UI"` (fontdb falls back for
  CJK). Sub-pixel text is dropped. Text is XML-escaped.
- Core budgets bound the SVG size; no extra cap here.

## Integration points (all in `explorer_preview.rs`)

- `load()` arm; module registered at the top as `#[path = "explorer_cad.rs"] mod cad;`.
- `on_stage`/`media_loading` include `FileKind::Cad` (pulsing placeholder while reading).
- `preview_details` and `look_meta` skip the raster pixel size for `FileKind::Cad` (a drawing
  has no pixel size; the 2048-bitmap's is not its) — same rule as SVG.
- Type identity: `FileKind::Cad`, `FtCad` glyph (`hue(225)`), `type.dwg`/`type.dxf` (7
  locales), icon view keeps the theme glyph (no Windows type icon; `wants_type_icon` is false
  for known kinds).

## Tests

- `explorer_cad::tests`: paper/ink mapping, conjugation values, text escaping and sub-pixel
  dropping, point crosses.
- `tests_preview_media::cad_drawings_are_rendered_in_the_preview`: FakeFs DXF → image
  2064×1040 (200×100 drawing + margin), no pixel-size row, real pixels have dark ink on
  white paper; a rejected file shows `Unreadable`.
- Parse rules and the DWG roundtrip live in the core guide (`cad-preview.md`).
