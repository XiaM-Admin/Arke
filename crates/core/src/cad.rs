//! DWG/DXF drawings for previews.
//!
//! [`parse`] reads a drawing with `acadrust` and compiles its model space into flat geometry:
//! polylines, text with its baseline basis, and deduplicated block instances. Layer and block
//! colour inheritance is resolved here; hidden layers and external references are skipped. The
//! app serializes the result to SVG and rasterizes it — this module draws nothing.

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt;
use std::io::Cursor;

use acadrust::entities::mtext_format::parse_plain_text;
use acadrust::entities::{
    TextHorizontalAlignment as Horizontal, TextVerticalAlignment as Vertical,
};
use acadrust::types::{Matrix3, Transform};
use acadrust::{CadDocument, Color, DwgReader, DxfReader, EntityType as E, Handle, Vector3};

/// A point in drawing coordinates (y up, like DXF's WCS).
pub type Point = [f64; 2];
/// A colour, 8 bits per channel.
pub type Ink = [u8; 3];

/// Deepest block nesting compiled; deeper inserts are skipped.
const MAX_DEPTH: usize = 48;
/// Points across the whole drawing; past this the preview stops growing.
const MAX_POINTS: usize = 500_000;
/// Text runs across the whole drawing.
const MAX_TEXTS: usize = 20_000;
/// Compiled block definitions (one per block/layer/colour/projection combination).
const MAX_BLOCKS: usize = 1024;
/// Segments a full circle is sampled into.
const ARC_SEGMENTS: usize = 96;

/// Model-space geometry of a drawing, in drawing coordinates.
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    /// The file's format token, e.g. `AC1032` (R2018).
    pub version: String,
    /// Bounds of everything drawn; `None` when the model space is empty.
    pub extents: Option<Extents>,
    /// Model-space items.
    pub root: Vec<Item>,
    /// Deduplicated block definitions referenced by [`Item::Instance`].
    pub blocks: Vec<Block>,
    /// Entities and instances left out by the depth, cycle or budget guards.
    pub skipped: usize,
    /// A geometry budget cut the drawing short.
    pub truncated: bool,
}

/// Bounds in drawing coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extents {
    /// Smallest x and y.
    pub min: Point,
    /// Largest x and y.
    pub max: Point,
}

impl Extents {
    /// The four corners, clockwise from `min` in screen terms (no order is guaranteed).
    pub const fn corners(&self) -> [Point; 4] {
        [
            self.min,
            [self.max[0], self.min[1]],
            self.max,
            [self.min[0], self.max[1]],
        ]
    }
}

/// A reusable block definition with its local bounds.
#[derive(Clone, Debug, Default)]
pub struct Block {
    /// Local geometry, drawn wherever an [`Item::Instance`] places it.
    pub items: Vec<Item>,
    /// Local bounds of `items`; `None` when it is empty.
    pub extents: Option<Extents>,
}

/// One piece of compiled geometry.
#[derive(Clone, Debug)]
pub enum Item {
    /// A stroked polyline (a single point draws as a small cross), or a filled polygon.
    Path {
        /// Vertices in drawing coordinates.
        points: Vec<Point>,
        /// Resolved colour.
        ink: Ink,
        /// Whether the path is filled instead of stroked.
        fill: bool,
    },
    /// A line of text: `origin` on the baseline, `u` along it and `v` up (both scaled by height).
    Text {
        /// Baseline origin.
        origin: Point,
        /// Baseline direction times the run's height and width factor.
        u: Point,
        /// Ascent direction times the height.
        v: Point,
        /// Plain text (formatting codes removed, whitespace collapsed).
        text: String,
        /// Horizontal anchor: 0 left, 1 centre, 2 right.
        anchor: u8,
        /// Vertical anchor: 0 baseline, 1 top, 2 middle, 3 bottom.
        baseline: u8,
        /// Resolved colour.
        ink: Ink,
    },
    /// A block instance: `matrix` is `[a b c d e f]`, `x' = a·x + c·y + e`,
    /// `y' = b·x + d·y + f`.
    Instance {
        /// Index into [`Drawing::blocks`].
        block: usize,
        /// The instance transform.
        matrix: [f64; 6],
    },
}

/// Why a file could not be read as a drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CadError {
    /// The extension is neither `dwg` nor `dxf`.
    Unsupported,
    /// The parser rejected the file.
    Read(String),
}

impl fmt::Display for CadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("not a DWG or DXF drawing"),
            Self::Read(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for CadError {}

/// Reads `bytes` as a drawing; `extension` (`dwg` or `dxf`, any case) picks the parser.
pub fn parse(bytes: Vec<u8>, extension: &str) -> Result<Drawing, CadError> {
    let doc = read_document(bytes, extension)?;
    Ok(compile(&doc))
}

fn read_document(bytes: Vec<u8>, extension: &str) -> Result<CadDocument, CadError> {
    let input = Cursor::new(bytes);
    match extension.to_ascii_lowercase().as_str() {
        "dwg" => DwgReader::from_stream(input).read(),
        "dxf" => DxfReader::from_reader(input).and_then(DxfReader::read),
        _ => return Err(CadError::Unsupported),
    }
    .map_err(|error| CadError::Read(error.to_string()))
}

fn compile(doc: &CadDocument) -> Drawing {
    let mut compiler = Compiler {
        doc,
        blocks: Vec::new(),
        compiled: HashMap::new(),
        ancestors: Vec::new(),
        points: 0,
        texts: 0,
        skipped: 0,
        truncated: false,
    };
    let mut root = Vec::new();
    for entity in doc.model_space_entities() {
        compiler.entity(
            entity,
            &Transform::identity(),
            "0",
            Color::Index(7),
            &mut root,
        );
    }
    let extents = compiler.extents_of(&root);
    Drawing {
        version: doc.version.as_str().to_owned(),
        extents,
        root,
        blocks: compiler.blocks,
        skipped: compiler.skipped,
        truncated: compiler.truncated,
    }
}

/// One compiled block variant: the same block placed on another layer or in another colour is
/// compiled again, since its children inherit both.
#[derive(Hash, Eq, PartialEq)]
struct BlockKey {
    handle: Handle,
    layer: String,
    ink: Ink,
    /// Tilted instances bake their z projection into the definition; different projections are
    /// different definitions.
    projection: Option<[u64; 6]>,
}

struct Compiler<'a> {
    doc: &'a CadDocument,
    blocks: Vec<Block>,
    compiled: HashMap<BlockKey, usize>,
    ancestors: Vec<Handle>,
    points: usize,
    texts: usize,
    skipped: usize,
    truncated: bool,
}

impl Compiler<'_> {
    /// Compiles one entity into `out`. `frame` maps the entity's coordinates to the enclosing
    /// space, `parent_layer`/`parent` are the enclosing block instance's layer and colour (used
    /// for layer `"0"` and `ByBlock`).
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per entity type, mirroring the DXF entity list"
    )]
    fn entity(
        &mut self,
        entity: &E,
        frame: &Transform,
        parent_layer: &str,
        parent: Color,
        out: &mut Vec<Item>,
    ) {
        let common = entity.common();
        let layer = if common.layer == "0" {
            parent_layer
        } else {
            common.layer.as_str()
        };
        let properties = self.doc.layers.get(layer);
        if common.invisible || properties.is_some_and(|value| !value.is_visible()) {
            return;
        }
        let color = match common.color {
            Color::ByLayer => properties.map_or(parent, |value| value.color),
            Color::ByBlock => parent,
            other => other,
        };
        let ink = ink_of(color);
        let point = |p: Vector3| xy(frame.apply(p));
        let vector = |p: Vector3| xy(frame.matrix.transform_direction(p));
        let curve = |center: Vector3, u: Vector3, v: Vector3, start: f64, sweep: f64| {
            arc_points(point(center), vector(u), vector(v), start, sweep)
        };
        let label = |p: Vector3,
                     angle: f64,
                     height: f64,
                     width: f64,
                     basis: Matrix3,
                     value: String,
                     anchor: u8,
                     baseline: u8|
         -> Option<Item> {
            let text = collapse(&value);
            if text.is_empty() {
                return None;
            }
            let (sin, cos) = angle.sin_cos();
            Some(Item::Text {
                origin: point(p),
                u: vector(basis * Vector3::new(cos * height * width, sin * height * width, 0.)),
                v: vector(basis * Vector3::new(-sin * height, cos * height, 0.)),
                text,
                anchor,
                baseline,
                ink,
            })
        };
        match entity {
            E::Line(line) => {
                let points = vec![point(line.start), point(line.end)];
                self.emit_path(out, points, ink, false);
            }
            E::Point(p) => {
                let points = vec![point(p.location)];
                self.emit_path(out, points, ink, false);
            }
            E::Circle(circle) => {
                let (u, v) = circle.axes_wcs();
                let points = curve(
                    circle.center_wcs(),
                    u * circle.radius,
                    v * circle.radius,
                    0.,
                    TAU,
                );
                self.emit_path(out, points, ink, false);
            }
            E::Arc(arc) => {
                let center = arc.center_wcs();
                let points = curve(
                    center,
                    arc.point_at_angle_wcs(0.) - center,
                    arc.point_at_angle_wcs(FRAC_PI_2) - center,
                    arc.start_angle,
                    arc.sweep_angle(),
                );
                self.emit_path(out, points, ink, false);
            }
            E::Ellipse(ellipse) => {
                let v = ellipse.normal.normalize().cross(&ellipse.major_axis)
                    * ellipse.minor_axis_ratio;
                let sweep = if ellipse.is_full() {
                    TAU
                } else {
                    (ellipse.end_parameter - ellipse.start_parameter).rem_euclid(TAU)
                };
                let points = curve(
                    ellipse.center,
                    ellipse.major_axis,
                    v,
                    ellipse.start_parameter,
                    sweep,
                );
                self.emit_path(out, points, ink, false);
            }
            E::Text(text) => {
                let basis = Matrix3::arbitrary_axis(text.normal);
                let anchor = match text.horizontal_alignment {
                    Horizontal::Center | Horizontal::Middle => 1,
                    Horizontal::Right => 2,
                    _ => 0,
                };
                let baseline = match text.vertical_alignment {
                    Vertical::Top => 1,
                    Vertical::Middle => 2,
                    Vertical::Bottom => 3,
                    Vertical::Baseline => 0,
                };
                let at = if anchor != 0 || baseline != 0 {
                    text.alignment_point.unwrap_or(text.insertion_point)
                } else {
                    text.insertion_point
                };
                let item = label(
                    basis * at,
                    text.rotation,
                    text.height,
                    text.width_factor,
                    basis,
                    parse_plain_text(&text.value).to_plain_text(),
                    anchor,
                    baseline,
                );
                self.push_text(out, item);
            }
            E::MText(text) => {
                // AutoCAD lays MTEXT out line by line: `\P` starts a paragraph, the reference
                // width wraps it, and the attachment point places each line. `explode` yields
                // those lines as Text entities with their own origins, so a label stacked one
                // character per line stays a column and keeps its breaks instead of collapsing
                // into one long line.
                let parts = E::MText(text.clone()).explode();
                if parts.is_empty() {
                    self.skipped += 1;
                    return;
                }
                for part in &parts {
                    self.entity(part, frame, parent_layer, parent, out);
                }
            }
            E::AttributeEntity(attribute) if attribute.is_visible() => {
                let basis = Matrix3::arbitrary_axis(attribute.normal);
                let item = label(
                    basis * attribute.insertion_point,
                    attribute.rotation,
                    attribute.height,
                    attribute.width_factor,
                    basis,
                    parse_plain_text(&attribute.value).to_plain_text(),
                    0,
                    0,
                );
                self.push_text(out, item);
            }
            E::Solid(solid) => {
                let basis = Matrix3::arbitrary_axis(solid.normal);
                let points = [
                    solid.first_corner,
                    solid.second_corner,
                    solid.fourth_corner,
                    solid.third_corner,
                ]
                .map(|corner| point(basis * corner))
                .to_vec();
                self.emit_path(out, points, ink, true);
            }
            E::Face3D(face) => {
                let points = [
                    face.first_corner,
                    face.second_corner,
                    face.third_corner,
                    face.fourth_corner,
                    face.first_corner,
                ]
                .map(point)
                .to_vec();
                self.emit_path(out, points, ink, false);
            }
            E::Insert(insert) => {
                let Some(record) = self.doc.block_records.get(&insert.block_name) else {
                    self.skipped += 1;
                    return;
                };
                if record.flags.is_xref || record.flags.is_xref_overlay || record.flags.is_external
                {
                    self.skipped += 1;
                    return;
                }
                let base = match self.doc.get_entity(record.block_entity_handle) {
                    Some(E::Block(block)) => block.base_point,
                    _ => record.base_point,
                };
                let positions = insert.array_points();
                if positions.is_empty() {
                    self.skipped += 1;
                    return;
                }
                let matrix = insert
                    .get_transform()
                    .compose(&Transform::from_translation(base * -1.));
                let axes = Matrix3::arbitrary_axis(insert.normal);
                for position in positions {
                    let shift =
                        Transform::from_translation(axes * (position - insert.insert_point));
                    self.instance(
                        &insert.block_name,
                        record.handle,
                        frame.compose(&shift.compose(&matrix)),
                        layer,
                        color,
                        out,
                    );
                }
                for attribute in &insert.attributes {
                    self.entity(
                        &E::AttributeEntity(attribute.clone()),
                        frame,
                        layer,
                        color,
                        out,
                    );
                }
            }
            E::Spline(_) | E::Helix(_) => {
                let mut points: Vec<Point> = Vec::new();
                for segment in entity.flatten() {
                    if let E::Line(line) = segment {
                        if points.is_empty() {
                            points.push(point(line.start));
                        }
                        if self.points + points.len() >= MAX_POINTS {
                            self.truncated = true;
                            break;
                        }
                        points.push(point(line.end));
                    }
                }
                if points.is_empty() {
                    self.skipped += 1;
                    return;
                }
                self.emit_path(out, points, ink, false);
            }
            E::Block(_)
            | E::BlockEnd(_)
            | E::Seqend(_)
            | E::AttributeDefinition(_)
            | E::AttributeEntity(_) => {}
            _ => {
                let parts = entity.flatten();
                if parts.is_empty() {
                    self.skipped += 1;
                } else {
                    for part in &parts {
                        self.entity(part, frame, layer, color, out);
                    }
                }
            }
        }
    }

    /// Compiles `block_name` placed by `world` (block-local coordinates to world) into `out`.
    /// Definitions are compiled once per layer/colour/projection and shared by every instance.
    fn instance(
        &mut self,
        block_name: &str,
        handle: Handle,
        world: Transform,
        layer: &str,
        color: Color,
        out: &mut Vec<Item>,
    ) {
        if self.ancestors.contains(&handle) || self.ancestors.len() >= MAX_DEPTH {
            self.skipped += 1;
            return;
        }
        let m = world.matrix.m;
        // A planar insert needs only an affine instance matrix. A tilted one bakes its z
        // projection into the definition, so the instance keeps the XY linear part alone.
        let tilted = m[0][2].abs() > 1e-12 || m[1][2].abs() > 1e-12;
        let projection = tilted
            .then(|| [m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2]].map(f64::to_bits));
        let key = BlockKey {
            handle,
            layer: layer.to_owned(),
            ink: ink_of(color),
            projection,
        };
        let id = if let Some(&id) = self.compiled.get(&key) {
            id
        } else {
            if self.blocks.len() >= MAX_BLOCKS {
                self.truncated = true;
                return;
            }
            let id = self.blocks.len();
            self.blocks.push(Block::default());
            self.ancestors.push(handle);
            let mut frame = Transform::identity();
            if tilted {
                frame.matrix.m[0] = [m[0][0], m[0][1], m[0][2], 0.];
                frame.matrix.m[1] = [m[1][0], m[1][1], m[1][2], 0.];
            }
            let mut items = Vec::new();
            let doc = self.doc;
            for child in doc.entities_in_block(block_name) {
                self.entity(child, &frame, layer, color, &mut items);
            }
            self.ancestors.pop();
            let extents = self.extents_of(&items);
            self.blocks[id] = Block { items, extents };
            self.compiled.insert(key, id);
            id
        };
        let linear = if tilted {
            [1., 0., 0., 1.]
        } else {
            [m[0][0], m[1][0], m[0][1], m[1][1]]
        };
        out.push(Item::Instance {
            block: id,
            matrix: [linear[0], linear[1], linear[2], linear[3], m[0][3], m[1][3]],
        });
    }

    fn emit_path(&mut self, out: &mut Vec<Item>, points: Vec<Point>, ink: Ink, fill: bool) {
        if points.is_empty() {
            return;
        }
        if self.points + points.len() > MAX_POINTS {
            self.truncated = true;
            return;
        }
        self.points += points.len();
        out.push(Item::Path { points, ink, fill });
    }

    fn push_text(&mut self, out: &mut Vec<Item>, item: Option<Item>) {
        let Some(item) = item else { return };
        if self.texts >= MAX_TEXTS {
            self.truncated = true;
            return;
        }
        self.texts += 1;
        out.push(item);
    }

    fn extents_of(&self, items: &[Item]) -> Option<Extents> {
        let mut extents: Option<Extents> = None;
        for item in items {
            match item {
                Item::Path { points, .. } => {
                    for point in points {
                        extend(&mut extents, *point);
                    }
                }
                Item::Text { origin, v, .. } => {
                    extend(&mut extents, *origin);
                    extend(&mut extents, [origin[0] + v[0], origin[1] + v[1]]);
                }
                Item::Instance { block, matrix } => {
                    if let Some(local) = self.blocks.get(*block).and_then(|block| block.extents) {
                        for corner in local.corners() {
                            extend(&mut extents, apply(*matrix, corner));
                        }
                    }
                }
            }
        }
        extents
    }
}

fn ink_of(color: Color) -> Ink {
    color.rgb().map_or([232, 235, 239], |(r, g, b)| [r, g, b])
}

const fn xy(p: Vector3) -> Point {
    [p.x, p.y]
}

/// Applies a `[a b c d e f]` matrix to `p`.
const fn apply(matrix: [f64; 6], p: Point) -> Point {
    [
        matrix[0] * p[0] + matrix[2] * p[1] + matrix[4],
        matrix[1] * p[0] + matrix[3] * p[1] + matrix[5],
    ]
}

fn extend(extents: &mut Option<Extents>, p: Point) {
    if !p[0].is_finite() || !p[1].is_finite() {
        return;
    }
    match extents {
        Some(e) => {
            e.min[0] = e.min[0].min(p[0]);
            e.min[1] = e.min[1].min(p[1]);
            e.max[0] = e.max[0].max(p[0]);
            e.max[1] = e.max[1].max(p[1]);
        }
        None => {
            *extents = Some(Extents { min: p, max: p });
        }
    }
}

/// Samples `center + u·cos(t) + v·sin(t)` for `t` from `start` over `sweep`.
fn arc_points(center: Point, u: Point, v: Point, start: f64, sweep: f64) -> Vec<Point> {
    if !sweep.is_finite() || sweep.abs() < 1e-12 {
        return Vec::new();
    }
    let steps = ((sweep.abs() / TAU * ARC_SEGMENTS as f64).ceil() as usize).clamp(4, 256);
    (0..=steps)
        .map(|i| {
            let t = start + sweep * (i as f64 / steps as f64);
            let (sin, cos) = t.sin_cos();
            [
                center[0] + u[0] * cos + v[0] * sin,
                center[1] + u[1] * cos + v[1] * sin,
            ]
        })
        .collect()
}

/// Plain text on one line: runs of whitespace (including MTEXT paragraph breaks) become one
/// space, which is how a single-line preview draws them.
fn collapse(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal R12 ASCII DXF: layer table (layer `0` and a hidden red layer), a `CHAIR` block
    /// with a circle, and model-space lines, text and a block insert.
    fn fixture() -> String {
        fixture_with(true)
    }

    fn fixture_with(entities: bool) -> String {
        let mut pairs: Vec<(&str, &str)> = vec![
            ("0", "SECTION"),
            ("2", "HEADER"),
            ("9", "$ACADVER"),
            ("1", "AC1009"),
            ("0", "ENDSEC"),
            ("0", "SECTION"),
            ("2", "TABLES"),
            ("0", "TABLE"),
            ("2", "LAYER"),
            ("70", "2"),
            ("0", "LAYER"),
            ("2", "0"),
            ("70", "0"),
            ("62", "7"),
            ("6", "CONTINUOUS"),
            ("0", "LAYER"),
            ("2", "HIDDEN"),
            ("70", "0"),
            // A negative colour index turns a layer off in DXF.
            ("62", "-1"),
            ("6", "CONTINUOUS"),
            ("0", "ENDTAB"),
            ("0", "ENDSEC"),
            ("0", "SECTION"),
            ("2", "BLOCKS"),
            ("0", "BLOCK"),
            ("8", "0"),
            ("2", "CHAIR"),
            ("70", "0"),
            ("10", "0"),
            ("20", "0"),
            ("30", "0"),
            ("0", "CIRCLE"),
            ("8", "0"),
            ("10", "5"),
            ("20", "5"),
            ("30", "0"),
            ("40", "2"),
            ("0", "ENDBLK"),
            ("0", "ENDSEC"),
            ("0", "SECTION"),
            ("2", "ENTITIES"),
        ];
        if entities {
            pairs.extend([
                ("0", "LINE"),
                ("8", "0"),
                ("10", "0"),
                ("20", "0"),
                ("30", "0"),
                ("11", "100"),
                ("21", "0"),
                ("31", "0"),
                ("0", "LINE"),
                ("8", "HIDDEN"),
                ("10", "0"),
                ("20", "10"),
                ("30", "0"),
                ("11", "100"),
                ("21", "10"),
                ("31", "0"),
                ("0", "TEXT"),
                ("8", "0"),
                ("10", "10"),
                ("20", "20"),
                ("30", "0"),
                ("40", "5"),
                ("1", "HELLO"),
                ("0", "INSERT"),
                ("8", "0"),
                ("2", "CHAIR"),
                ("10", "50"),
                ("20", "50"),
                ("30", "0"),
            ]);
        }
        pairs.extend([("0", "ENDSEC"), ("0", "EOF")]);
        let mut dxf = String::new();
        for (code, value) in pairs {
            dxf.push_str(code);
            dxf.push('\n');
            dxf.push_str(value);
            dxf.push('\n');
        }
        dxf
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "{actual} should be {expected}"
        );
    }

    #[test]
    fn compiles_lines_text_and_a_block_insert() {
        let drawing = parse(fixture().into_bytes(), "dxf").expect("fixture parses");
        assert_eq!(drawing.version, "AC1009");
        assert!(!drawing.truncated);
        assert_eq!(drawing.skipped, 0);

        // The line on the hidden layer is skipped; the visible line, the text and the insert
        // remain.
        let paths: Vec<_> = drawing
            .root
            .iter()
            .filter(|item| matches!(item, Item::Path { .. }))
            .collect();
        assert_eq!(paths.len(), 1, "the hidden layer's line is not drawn");
        let Item::Path { points, .. } = paths[0] else {
            unreachable!()
        };
        assert_eq!(points.len(), 2);

        let texts: Vec<_> = drawing
            .root
            .iter()
            .filter_map(|item| match item {
                Item::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["HELLO"]);

        let instances: Vec<_> = drawing
            .root
            .iter()
            .filter_map(|item| match item {
                Item::Instance { block, matrix } => Some((*block, *matrix)),
                _ => None,
            })
            .collect();
        assert_eq!(instances.len(), 1);
        let (block, matrix) = instances[0];
        assert_eq!(block, 0);
        // The insert sits at (50, 50).
        assert_close(matrix[4], 50.);
        assert_close(matrix[5], 50.);

        // The shared block was compiled once: a sampled circle at radius 2.
        assert_eq!(drawing.blocks.len(), 1);
        let Item::Path { points, .. } = &drawing.blocks[0].items[0] else {
            panic!("the block holds the circle")
        };
        assert_eq!(points.len(), ARC_SEGMENTS + 1);

        // Bounds cover the line (0..=100), the text origin plus its height, and the block's
        // circle (local (5, 5) ± 2) placed at (50, 50), whose top is 57.
        let extents = drawing.extents.expect("geometry has bounds");
        assert_close(extents.min[0], 0.);
        assert_close(extents.max[0], 100.);
        assert_close(extents.min[1], 0.);
        assert_close(extents.max[1], 57.);
    }

    #[test]
    fn empty_model_space_has_no_extents() {
        let drawing = parse(fixture_with(false).into_bytes(), "dxf").expect("document parses");
        assert!(drawing.root.is_empty());
        assert!(drawing.extents.is_none());
    }

    /// A minimal drawing around one entity, in the R12 ASCII DXF the other fixtures use.
    fn drawing_with(entity: &[(&str, &str)]) -> Drawing {
        let mut pairs: Vec<(&str, &str)> = vec![
            ("0", "SECTION"),
            ("2", "HEADER"),
            ("9", "$ACADVER"),
            ("1", "AC1009"),
            ("0", "ENDSEC"),
            ("0", "SECTION"),
            ("2", "ENTITIES"),
        ];
        pairs.extend_from_slice(entity);
        pairs.extend([("0", "ENDSEC"), ("0", "EOF")]);
        let mut dxf = String::new();
        for (code, value) in pairs {
            dxf.push_str(code);
            dxf.push('\n');
            dxf.push_str(value);
            dxf.push('\n');
        }
        parse(dxf.into_bytes(), "dxf").expect("fixture parses")
    }

    fn texts_of(drawing: &Drawing) -> Vec<(String, Point, Point, Point)> {
        drawing
            .root
            .iter()
            .filter_map(|item| match item {
                Item::Text {
                    text, origin, u, v, ..
                } => Some((text.clone(), *origin, *u, *v)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn mtext_keeps_its_line_breaks_and_column() {
        // One character per paragraph, top-left attached: the label stacks as a column.
        let drawing = drawing_with(&[
            ("0", "MTEXT"),
            ("8", "0"),
            ("10", "10"),
            ("20", "20"),
            ("30", "0"),
            ("40", "5"),
            ("71", "1"),
            ("1", "拼\\P版\\P方\\P向"),
        ]);
        let texts = texts_of(&drawing);
        assert_eq!(
            texts
                .iter()
                .map(|(text, ..)| text.as_str())
                .collect::<Vec<_>>(),
            ["拼", "版", "方", "向"]
        );
        // The first baseline sits one height below the top-left insertion point, then every
        // line a 5/3 height further down (AutoCAD's default line spacing).
        let spacing = 5. * 5. / 3.;
        for (index, (_, origin, ..)) in texts.iter().enumerate() {
            assert_close(origin[0], 10.);
            assert_close(origin[1], 15. - spacing * index as f64);
        }
        // The column's bounds cover its lowest line, not just the insertion point.
        let extents = drawing.extents.expect("bounds");
        assert_close(extents.min[1], 15. - spacing * 3.);
    }

    #[test]
    fn rotated_text_keeps_its_direction() {
        let drawing = drawing_with(&[
            ("0", "TEXT"),
            ("8", "0"),
            ("10", "10"),
            ("20", "20"),
            ("30", "0"),
            ("40", "5"),
            ("50", "90"),
            ("1", "UP"),
        ]);
        let [(text, origin, u, v)] = texts_of(&drawing).try_into().expect("one text");
        assert_eq!(text, "UP");
        assert_close(origin[0], 10.);
        assert_close(origin[1], 20.);
        // 90°: the baseline runs up the page and the ascent points left.
        assert_close(u[0], 0.);
        assert_close(u[1], 5.);
        assert_close(v[0], -5.);
        assert_close(v[1], 0.);
    }

    #[test]
    fn rejects_other_extensions_and_garbage() {
        assert_eq!(
            parse(fixture().into_bytes(), "step").unwrap_err(),
            CadError::Unsupported
        );
        assert!(matches!(
            parse(b"not a drawing".to_vec(), "dxf").unwrap_err(),
            CadError::Read(_)
        ));
        assert!(matches!(
            parse(b"not a drawing".to_vec(), "dwg").unwrap_err(),
            CadError::Read(_)
        ));
    }

    /// A DXF read here can be written back as DWG by `acadrust` and read again, so both parsers
    /// share the same compiled result.
    #[test]
    fn dwg_roundtrip_matches_the_dxf() {
        let from_dxf = parse(fixture().into_bytes(), "dxf").expect("fixture parses");
        let document = read_document(fixture().into_bytes(), "dxf").expect("fixture reads");
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("chair.dwg");
        acadrust::DwgWriter::write_to_file(&path, &document).expect("the fixture writes as DWG");
        let bytes = std::fs::read(&path).expect("the written DWG reads back");
        let from_dwg = parse(bytes, "dwg").expect("the written DWG parses");

        assert_eq!(from_dwg.version, from_dxf.version);
        assert_eq!(
            from_dwg
                .root
                .iter()
                .filter(|item| matches!(item, Item::Path { .. }))
                .count(),
            from_dxf
                .root
                .iter()
                .filter(|item| matches!(item, Item::Path { .. }))
                .count()
        );
        assert_eq!(from_dwg.blocks.len(), from_dxf.blocks.len());
        let extents = from_dwg.extents.expect("bounds");
        assert_close(extents.max[0], 100.);
    }

    #[test]
    fn near_white_ink_is_kept_for_the_app_to_map() {
        // Layer 0's colour (ACI 7) resolves to white; the app draws it as dark ink on paper.
        assert_eq!(ink_of(Color::Index(7)), [255, 255, 255]);
        assert_eq!(ink_of(Color::ByLayer), [232, 235, 239]);
        assert_eq!(
            ink_of(Color::Rgb {
                r: 12,
                g: 34,
                b: 56
            }),
            [12, 34, 56]
        );
    }
}
