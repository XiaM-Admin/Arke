//! Several images into one PDF: one image per A4 page.
//!
//! The pages are written as the images are read, not held until the end: a merge of forty photos
//! keeps one image's pixels (and their compressed bytes) in memory at a time. A baseline 8-bit
//! JPEG is embedded as it is (`/DCTDecode`), so phone photos are neither decoded nor re-encoded;
//! other formats are decoded upright, their transparency flattened on white, and deflated.
//!
//! Links are not followed: every source is read as a file. Cancelling, a failure or an
//! unreadable selection deletes the partial `.pdf.partial` file, so a broken PDF is never left
//! under the name the user will see.

use std::fs;
use std::io::{self, BufRead, BufWriter, Cursor, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use image::metadata::Orientation;
use image::{
    DynamicImage, GenericImageView as _, ImageDecoder as _, ImageFormat, ImageReader, Limits,
};
use rust_i18n::t;

/// Image formats the menu offers and [`merge`] can put on a page (the `image` crate's decoders).
///
/// The extension is only the menu's cheap check; what a file really is comes from its content.
pub const MERGEABLE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "gif", "bmp", "webp", "tif", "tiff",
];

/// Whether a file name looks like an image [`merge`] can read, for the context menu.
pub fn can_merge_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            MERGEABLE_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// A4 in points, and the white frame every page keeps around its image (12.7 mm).
const A4_WIDTH: f32 = 595.276;
const A4_HEIGHT: f32 = 841.89;
const PAGE_MARGIN: f32 = 36.0;

/// Bytes one image may take while it is decoded. Larger ones fail the decoder and are skipped.
const MAX_DECODE_ALLOC: u64 = 512 * 1024 * 1024;

/// Progress passed to [`MergeOptions::progress`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeProgress {
    /// Images attempted so far (written or skipped).
    pub files: u64,
    /// Images selected.
    pub total: u64,
    /// Bytes of sources attempted so far.
    pub done: u64,
    /// Bytes of all sources, when they could be measured.
    pub total_bytes: u64,
}

/// Result of [`merge`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeSummary {
    /// Pages written.
    pub pages: u64,
    /// Images the decoder rejected; the merge continues without them.
    pub skipped: u64,
    /// Stopped by `cancel`: the partial file was removed.
    pub cancelled: bool,
}

/// Why a merge could not be written.
///
/// Display is the localized, user-facing message (`pdf.*` keys in `core.yml`). Cancellation is not
/// an error: it is reported through [`MergeSummary::cancelled`].
#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    /// The destination file exists; a merge never overwrites.
    #[error("{}", t!("pdf.exists", path = .path.display()))]
    Exists {
        /// The existing destination.
        path: PathBuf,
    },
    /// The partial or the destination file could not be created.
    #[error("{}", t!("pdf.create_failed", path = .path.display(), error = .source))]
    Create {
        /// What was being created.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: io::Error,
    },
    /// The PDF could not be written.
    #[error("{}", t!("pdf.write_failed", error = .0))]
    Write(#[source] io::Error),
    /// No images at all were given.
    #[error("{}", t!("pdf.empty"))]
    Empty,
    /// Not one image could be read.
    #[error("{}", t!("pdf.nothing_readable"))]
    NothingReadable,
}

/// Callbacks and cancellation for [`merge`].
pub struct MergeOptions<'a> {
    /// Set from another thread to stop before the next image; the partial file is removed.
    pub cancel: &'a AtomicBool,
    /// Called before the first image and after each one.
    pub progress: &'a dyn Fn(MergeProgress),
}

/// Merges `sources` into `dest` (one image per A4 page) and returns what was written.
///
/// - Pages are in `sources` order. A4, portrait or landscape per image, a 36 pt margin, the image
///   scaled to fit without cropping and centred.
/// - Images that cannot be decoded are skipped and counted; the rest still make the PDF.
/// - Writes `dest`'s `.pdf.partial` neighbour and renames it on success. Cancel, failure or
///   nothing readable deletes the partial, so `dest` only ever names a complete PDF.
/// - Fails if `dest` exists (no overwrite); the caller picks a unique name first.
pub fn merge(
    sources: &[PathBuf],
    dest: &Path,
    opts: &MergeOptions<'_>,
) -> Result<MergeSummary, MergeError> {
    crate::fs::debug_assert_not_ui_thread("merge", dest);
    if sources.is_empty() {
        return Err(MergeError::Empty);
    }
    let total = sources.len() as u64;
    let sizes: Vec<u64> = sources
        .iter()
        .map(|path| fs::metadata(path).map_or(0, |meta| meta.len()))
        .collect();
    let total_bytes: u64 = sizes.iter().sum();
    (opts.progress)(MergeProgress {
        files: 0,
        total,
        done: 0,
        total_bytes,
    });
    if dest.exists() {
        return Err(MergeError::Exists {
            path: dest.to_path_buf(),
        });
    }
    let partial = dest.with_extension("pdf.partial");
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(|source| MergeError::Create {
            path: partial.clone(),
            source,
        })?;
    let mut summary = MergeSummary::default();
    let result = write_document(BufWriter::new(file), sources, &sizes, opts, &mut summary);
    if let Err(e) = result {
        let _ = fs::remove_file(&partial);
        return Err(MergeError::Write(e));
    }
    if summary.cancelled || summary.pages == 0 {
        let _ = fs::remove_file(&partial);
        return if summary.pages == 0 && !summary.cancelled {
            Err(MergeError::NothingReadable)
        } else {
            Ok(summary)
        };
    }
    fs::rename(&partial, dest).map_err(|source| {
        let _ = fs::remove_file(&partial);
        MergeError::Write(source)
    })?;
    Ok(summary)
}

/// An image ready for its page.
enum Prepared {
    /// A baseline JPEG, still compressed; `orientation` is applied by the page matrix.
    Jpeg {
        bytes: Vec<u8>,
        width: u32,
        height: u32,
        gray: bool,
        orientation: Orientation,
    },
    /// Decoded, turned upright, transparency flattened on white.
    Rgb {
        width: u32,
        height: u32,
        rgb: Vec<u8>,
    },
}

impl Prepared {
    /// Pixel size as the page shows it (turned for the sideways orientations).
    const fn page_pixels(&self) -> (u32, u32, Orientation) {
        match self {
            Self::Jpeg {
                width,
                height,
                orientation,
                ..
            } => (*width, *height, *orientation),
            Self::Rgb { width, height, .. } => (*width, *height, Orientation::NoTransforms),
        }
    }
}

/// What gets written into the PDF stream of one page.
struct PageLayout {
    width: f32,
    height: f32,
    /// `cm` operands mapping the image's unit square into the page.
    matrix: [f32; 6],
}

impl PageLayout {
    /// A4 page, image fitted into the margin box and centred, orientation applied.
    fn of(prepared: &Prepared) -> Self {
        let (raw_w, raw_h, orientation) = prepared.page_pixels();
        let sideways = turns_sideways(orientation);
        let (pixel_w, pixel_h) = if sideways {
            (raw_h, raw_w)
        } else {
            (raw_w, raw_h)
        };
        let (width, height) = if pixel_w > pixel_h {
            (A4_HEIGHT, A4_WIDTH)
        } else {
            (A4_WIDTH, A4_HEIGHT)
        };
        let available_w = width - 2.0 * PAGE_MARGIN;
        let available_h = height - 2.0 * PAGE_MARGIN;
        let scale = (available_w / pixel_w as f32).min(available_h / pixel_h as f32);
        let drawn_w = pixel_w as f32 * scale;
        let drawn_h = pixel_h as f32 * scale;
        let left = (width - drawn_w) / 2.0;
        let bottom = (height - drawn_h) / 2.0;
        let matrix = placement(orientation, drawn_w, drawn_h, left, bottom);
        Self {
            width,
            height,
            matrix,
        }
    }

    /// The page's content stream: draw the page's one image, `/Im0`.
    fn content(&self) -> String {
        let [a, b, c, d, e, f] = self.matrix.map(num);
        format!("q {a} {b} {c} {d} {e} {f} cm /Im0 Do Q\n")
    }
}

/// Which of the eight EXIF orientations this is (`1`..`8`).
const fn exif_case(orientation: Orientation) -> u8 {
    match orientation {
        Orientation::NoTransforms => 1,
        Orientation::FlipHorizontal => 2,
        Orientation::Rotate180 => 3,
        Orientation::FlipVertical => 4,
        Orientation::Rotate90FlipH => 5,
        Orientation::Rotate90 => 6,
        Orientation::Rotate270FlipH => 7,
        Orientation::Rotate270 => 8,
    }
}

/// An orientation that swaps width and height.
const fn turns_sideways(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

/// The `cm` matrix drawing an image of EXIF `orientation` into `drawn_w` × `drawn_h` whose lower
/// left corner is (`left`, `bottom`), the way `image`'s `apply_orientation` shows it.
///
/// PDF image space puts `(0, 0)` at the lower-left of the unit square and the first decoded sample
/// row along `y = 1`, so a raster point (s left→right, t top→bottom) enters the matrix as
/// `(s, 1 - t)`. An upright image is therefore `[w 0 0 h left bottom]` — `d` is positive; a
/// negative `d` mirrors the picture about its horizontal centre line.
fn placement(
    orientation: Orientation,
    drawn_w: f32,
    drawn_h: f32,
    left: f32,
    bottom: f32,
) -> [f32; 6] {
    match exif_case(orientation) {
        1 => [drawn_w, 0.0, 0.0, drawn_h, left, bottom],
        2 => [-drawn_w, 0.0, 0.0, drawn_h, left + drawn_w, bottom],
        3 => [
            -drawn_w,
            0.0,
            0.0,
            -drawn_h,
            left + drawn_w,
            bottom + drawn_h,
        ],
        4 => [drawn_w, 0.0, 0.0, -drawn_h, left, bottom + drawn_h],
        5 => [
            0.0,
            -drawn_h,
            -drawn_w,
            0.0,
            left + drawn_w,
            bottom + drawn_h,
        ],
        6 => [0.0, -drawn_h, drawn_w, 0.0, left, bottom + drawn_h],
        7 => [0.0, drawn_h, drawn_w, 0.0, left, bottom],
        _ => [0.0, drawn_h, -drawn_w, 0.0, left + drawn_w, bottom],
    }
}

/// A PDF number with at most four decimals, without trailing zeros ("0", "595.276", "-36.5").
fn num(value: f32) -> String {
    let mut out = format!("{:.4}", if value.abs() < 0.000_05 { 0.0 } else { value });
    if out.contains('.') {
        while out.ends_with('0') {
            out.pop();
        }
        if out.ends_with('.') {
            out.pop();
        }
    }
    out
}

/// Reads `sources`, writing the pages into a fresh PDF and into `summary`.
fn write_document<W: Write>(
    inner: W,
    sources: &[PathBuf],
    sizes: &[u64],
    opts: &MergeOptions<'_>,
    summary: &mut MergeSummary,
) -> io::Result<()> {
    let mut pdf = PdfWriter::new(inner);
    pdf.raw(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n")?;
    // Reserved ids: the page tree and the catalog. Pages take 3 objects each after them.
    let (root_id, catalog_id) = (1, 2);
    let mut next_id = 3;
    let mut page_ids: Vec<u32> = Vec::new();
    let mut done = 0;
    let total_bytes: u64 = sizes.iter().sum();
    for (source, size) in sources.iter().zip(sizes) {
        if opts.cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        match prepare(source) {
            Ok(image) => {
                let layout = PageLayout::of(&image);
                let (image_obj, content_obj, page_obj) = (next_id, next_id + 1, next_id + 2);
                next_id += 3;
                write_image(&mut pdf, image_obj, &image)?;
                write_stream(&mut pdf, content_obj, "", layout.content().as_bytes())?;
                write_page(&mut pdf, page_obj, root_id, image_obj, content_obj, &layout)?;
                page_ids.push(page_obj);
                summary.pages += 1;
            }
            Err(e) => {
                log::warn!("pdf merge skips {}: {e}", source.display());
                summary.skipped += 1;
            }
        }
        done += size;
        (opts.progress)(MergeProgress {
            files: summary.pages + summary.skipped,
            total: sources.len() as u64,
            done,
            total_bytes,
        });
    }
    if summary.cancelled || summary.pages == 0 {
        return Ok(());
    }
    write_page_tree(&mut pdf, root_id, &page_ids)?;
    write_catalog(&mut pdf, catalog_id, root_id)?;
    write_xref(&mut pdf, catalog_id)?;
    pdf.flush()
}

/// One image object: its JPEG as it is, or its deflated RGB pixels.
fn write_image<W: Write>(pdf: &mut PdfWriter<W>, id: u32, image: &Prepared) -> io::Result<()> {
    match image {
        Prepared::Jpeg {
            bytes,
            width,
            height,
            gray,
            ..
        } => {
            let color = if *gray { "/DeviceGray" } else { "/DeviceRGB" };
            let dict = format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                 /ColorSpace {color} /BitsPerComponent 8 /Filter /DCTDecode "
            );
            write_stream(pdf, id, &dict, bytes)
        }
        Prepared::Rgb { width, height, rgb } => {
            let (data, filter) = deflate(rgb);
            let filter = filter.map_or_else(String::new, |name| format!(" /Filter /{name}"));
            let dict = format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                 /ColorSpace /DeviceRGB /BitsPerComponent 8{filter} "
            );
            write_stream(pdf, id, &dict, &data)
        }
    }
}

/// Deflates `rgb`; uncompressed when deflate doesn't make it smaller.
fn deflate(rgb: &[u8]) -> (Vec<u8>, Option<&'static str>) {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    if encoder.write_all(rgb).is_err() {
        return (rgb.to_vec(), None);
    }
    let Ok(data) = encoder.finish() else {
        return (rgb.to_vec(), None);
    };
    if data.len() < rgb.len() {
        (data, Some("FlateDecode"))
    } else {
        (rgb.to_vec(), None)
    }
}

/// Writes the page object: A4 media box, the image and its content stream.
fn write_page<W: Write>(
    pdf: &mut PdfWriter<W>,
    id: u32,
    pages_id: u32,
    image_id: u32,
    content_id: u32,
    layout: &PageLayout,
) -> io::Result<()> {
    let (w, h) = (num(layout.width), num(layout.height));
    pdf.object(id, |pdf| {
        write!(
            pdf.out,
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {w} {h}] \
             /Resources << /XObject << /Im0 {image_id} 0 R >> >> \
             /Contents {content_id} 0 R >>\nendobj\n"
        )
    })
}

fn write_page_tree<W: Write>(pdf: &mut PdfWriter<W>, id: u32, page_ids: &[u32]) -> io::Result<()> {
    pdf.begin(id)?;
    write!(pdf.out, "<< /Type /Pages /Kids [")?;
    for page in page_ids {
        write!(pdf.out, "{page} 0 R ")?;
    }
    write!(pdf.out, "] /Count {} >>\nendobj\n", page_ids.len())?;
    Ok(())
}

fn write_catalog<W: Write>(pdf: &mut PdfWriter<W>, id: u32, pages_id: u32) -> io::Result<()> {
    pdf.object(id, |pdf| {
        write!(
            pdf.out,
            "<< /Type /Catalog /Pages {pages_id} 0 R >>\nendobj\n"
        )
    })
}

/// The classic cross-reference table, trailer and EOF.
fn write_xref<W: Write>(pdf: &mut PdfWriter<W>, catalog_id: u32) -> io::Result<()> {
    let xref_at = pdf.out.written;
    let count = pdf.offsets.len();
    write!(pdf.out, "xref\n0 {count}\n0000000000 65535 f \n")?;
    for offset in pdf.offsets.iter().skip(1) {
        writeln!(pdf.out, "{offset:010} 00000 n ")?;
    }
    write!(
        pdf.out,
        "trailer\n<< /Size {count} /Root {catalog_id} 0 R >>\nstartxref\n{xref_at}\n%%EOF\n"
    )
}

/// Bytes written so far, including the stream data.
struct Counting<W> {
    inner: W,
    written: u64,
}

impl<W: Write> Counting<W> {
    const fn new(inner: W) -> Self {
        Self { inner, written: 0 }
    }
}

impl<W: Write> Write for Counting<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Writes PDF objects in order and remembers where each one starts, for the xref table.
struct PdfWriter<W: Write> {
    out: Counting<W>,
    /// Byte offset of object `id`, `offsets[0]` unused (the free object).
    offsets: Vec<u64>,
}

impl<W: Write> PdfWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            out: Counting::new(inner),
            offsets: vec![0],
        }
    }

    fn raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)
    }

    fn begin(&mut self, id: u32) -> io::Result<()> {
        let at = id as usize;
        if self.offsets.len() <= at {
            self.offsets.resize(at + 1, 0);
        }
        self.offsets[at] = self.out.written;
        writeln!(self.out, "{id} 0 obj")
    }

    /// `body` closes the object itself (it ends with `endobj`), so every writer can shape its
    /// dictionary and stream exactly.
    fn object(
        &mut self,
        id: u32,
        body: impl FnOnce(&mut Self) -> io::Result<()>,
    ) -> io::Result<()> {
        self.begin(id)?;
        body(self)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A stream object (`/Length` set here) with `dict`'s entries in front of it.
fn write_stream<W: Write>(
    pdf: &mut PdfWriter<W>,
    id: u32,
    dict: &str,
    data: &[u8],
) -> io::Result<()> {
    pdf.begin(id)?;
    write!(pdf.out, "<< /Length {} {dict}>>\nstream\n", data.len())?;
    pdf.out.write_all(data)?;
    write!(pdf.out, "\nendstream\nendobj\n")
}

/// Reads one source into [`Prepared`], or says why it can't.
fn prepare(path: &Path) -> Result<Prepared, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if reader.format() == Some(ImageFormat::Jpeg) {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        return prepare_jpeg(bytes);
    }
    decode_reader(reader)
}

/// A JPEG is embedded as it is when a PDF reader can render those bytes; otherwise decoded.
fn prepare_jpeg(bytes: Vec<u8>) -> Result<Prepared, String> {
    let Some(info) = jpeg_info(&bytes) else {
        return decode_jpeg(bytes);
    };
    if info.precision != 8
        || info.components == 0
        || info.components > 3
        || info.width == 0
        || info.height == 0
    {
        return decode_jpeg(bytes);
    }
    let (orientation, dimensions) = jpeg_header(&bytes)?;
    if dimensions != (info.width, info.height) {
        // The header disagrees with its SOF: decode it rather than trust either.
        return decode_jpeg(bytes);
    }
    Ok(Prepared::Jpeg {
        bytes,
        width: dimensions.0,
        height: dimensions.1,
        gray: info.components == 1,
        orientation,
    })
}

/// Orientation and pixel size from a JPEG's header and EXIF, without decoding pixels.
fn jpeg_header(bytes: &[u8]) -> Result<(Orientation, (u32, u32)), String> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    Ok((orientation, decoder.dimensions()))
}

/// Decodes a JPEG from its bytes and prepares it as RGB.
fn decode_jpeg(bytes: Vec<u8>) -> Result<Prepared, String> {
    decode_reader(ImageReader::with_format(
        Cursor::new(bytes),
        ImageFormat::Jpeg,
    ))
}

/// Decodes from `reader` (format already known), turns it upright and flattens its alpha.
fn decode_reader<R>(mut reader: ImageReader<R>) -> Result<Prepared, String>
where
    R: BufRead + Seek,
{
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    let mut image = image;
    image.apply_orientation(orientation);
    let (width, height) = image.dimensions();
    let rgb = flatten_on_white(image);
    Ok(Prepared::Rgb { width, height, rgb })
}

/// The image's RGB pixels, its transparency composited on white paper.
fn flatten_on_white(image: DynamicImage) -> Vec<u8> {
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in rgba.pixels() {
        let alpha = u32::from(pixel[3]);
        for channel in &pixel.0[..3] {
            let value = (u32::from(*channel) * alpha + 255 * (255 - alpha)) / 255;
            rgb.push(value as u8);
        }
    }
    rgb
}

/// A baseline JPEG's shape, from its markers.
struct JpegInfo {
    precision: u8,
    width: u32,
    height: u32,
    components: u8,
}

/// Reads the SOF of a JPEG: `None` when it is not a baseline/extended-sequential 8-bit frame Arke
/// can hand to a PDF reader as it is.
fn jpeg_info(bytes: &[u8]) -> Option<JpegInfo> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut at = 2;
    while at < bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        at += 1;
        // Fill bytes before the marker.
        while at < bytes.len() && bytes[at] == 0xFF {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        // Markers without a length: TEM, RSTs and SOI. EOI or SOS before a SOF is not a JPEG
        // frame this can use.
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        if length < 2 || at + length > bytes.len() {
            return None;
        }
        // SOF0 (baseline) and SOF1 (extended sequential) both hold 8-bit Huffman-coded,
        // PDF-renderable frames; progressive and arithmetic ones go through the decoder.
        if matches!(marker, 0xC0 | 0xC1) {
            let segment = &bytes[at + 2..at + length];
            let [
                precision,
                height_hi,
                height_lo,
                width_hi,
                width_lo,
                components,
            ]: [u8; 6] = segment.get(..6)?.try_into().ok()?;
            if components > 4 {
                return None;
            }
            return Some(JpegInfo {
                precision,
                width: u32::from(u16::from_be_bytes([width_hi, width_lo])),
                height: u32::from(u16::from_be_bytes([height_hi, height_lo])),
                components,
            });
        }
        at += length;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::jpeg::JpegEncoder;
    use image::{Rgb, Rgba, RgbaImage};
    use lopdf::Document;
    use tempfile::TempDir;

    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, Rgba(color));
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn jpeg_bytes(width: u32, height: u32, orientation: Option<u16>) -> Vec<u8> {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
        });
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 95)
            .encode_image(&image)
            .unwrap();
        let Some(orientation) = orientation else {
            return jpeg;
        };
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend_from_slice(&u16::try_from(app1.len() + 2).unwrap().to_be_bytes());
        out.extend(app1);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    /// Runs a merge of `files` (in `dir`) and returns its result with the destination.
    fn run(
        dir: &Path,
        files: &[(&str, &[u8])],
        cancel: bool,
        dest: &str,
    ) -> (Result<MergeSummary, MergeError>, PathBuf) {
        let mut paths = Vec::new();
        for (name, bytes) in files {
            let path = dir.join(name);
            fs::write(&path, bytes).unwrap();
            paths.push(path);
        }
        let stop = AtomicBool::new(cancel);
        let progress = |_: MergeProgress| {};
        let dest = dir.join(dest);
        let result = merge(
            &paths,
            &dest,
            &MergeOptions {
                cancel: &stop,
                progress: &progress,
            },
        );
        (result, dest)
    }

    fn document(dest: &Path) -> Document {
        Document::load_mem(&fs::read(dest).unwrap()).expect("a readable PDF")
    }

    fn media_box(doc: &Document, page: u32) -> (f32, f32) {
        let pages = doc.get_pages();
        let id = *pages.get(&page).unwrap();
        let dict = doc.get_dictionary(id).unwrap();
        let array = dict.get(b"MediaBox").unwrap().as_array().unwrap();
        (array[2].as_float().unwrap(), array[3].as_float().unwrap())
    }

    fn image_stream(doc: &Document, page: u32) -> lopdf::Stream {
        let pages = doc.get_pages();
        let id = *pages.get(&page).unwrap();
        let dict = doc.get_dictionary(id).unwrap();
        let resources = dict.get(b"Resources").unwrap().as_dict().unwrap();
        let xobjects = resources.get(b"XObject").unwrap().as_dict().unwrap();
        let image = xobjects.get(b"Im0").unwrap().as_reference().unwrap();
        doc.get_object(image).unwrap().as_stream().unwrap().clone()
    }

    /// The six `cm` operands at the head of the page's content stream.
    fn content_matrix(doc: &Document, page: u32) -> [f32; 6] {
        let pages = doc.get_pages();
        let id = *pages.get(&page).unwrap();
        let dict = doc.get_dictionary(id).unwrap();
        let content = dict.get(b"Contents").unwrap().as_reference().unwrap();
        let stream = doc.get_object(content).unwrap().as_stream().unwrap();
        let text = String::from_utf8(stream.content.clone()).unwrap();
        let mut words = text.split_whitespace();
        assert_eq!(words.next(), Some("q"));
        let mut matrix = [0.0; 6];
        for slot in &mut matrix {
            *slot = words.next().unwrap().parse().unwrap();
        }
        matrix
    }

    #[test]
    fn mergeable_names_are_the_image_crate_formats() {
        for name in [
            "a.png", "b.JPG", "c.jpeg", "d.jfif", "e.gif", "f.bmp", "g.webp", "h.tif",
        ] {
            assert!(can_merge_name(name), "{name}");
        }
        for name in ["a.pdf", "b.heic", "c.avif", "d.svg", "e.txt", "noext"] {
            assert!(!can_merge_name(name), "{name}");
        }
    }

    #[test]
    fn each_image_gets_an_a4_page_of_its_own_orientation() {
        let guard = TempDir::new().unwrap();
        let red = png(4, 3, [255, 0, 0, 255]);
        let blue = png(3, 4, [0, 0, 255, 255]);
        let (result, dest) = run(
            guard.path(),
            &[("red.png", &red), ("blue.png", &blue)],
            false,
            "Photos.pdf",
        );
        let summary = result.expect("a merged PDF");
        assert_eq!((summary.pages, summary.skipped), (2, 0));

        let doc = document(&dest);
        assert_eq!(doc.get_pages().len(), 2);
        let (w, h) = media_box(&doc, 1);
        assert!(
            (w - A4_HEIGHT).abs() < 0.01 && (h - A4_WIDTH).abs() < 0.01,
            "{w}×{h}"
        );
        let (w, h) = media_box(&doc, 2);
        assert!(
            (w - A4_WIDTH).abs() < 0.01 && (h - A4_HEIGHT).abs() < 0.01,
            "{w}×{h}"
        );

        let pixels = image_stream(&doc, 1).decompressed_content().unwrap();
        assert_eq!(pixels, vec![255, 0, 0].repeat(4 * 3));
        let pixels = image_stream(&doc, 2).decompressed_content().unwrap();
        assert_eq!(pixels, vec![0, 0, 255].repeat(3 * 4));
        assert!(!guard.path().join("Photos.pdf.partial").exists());
    }

    #[test]
    fn transparency_is_flattened_on_white() {
        let guard = TempDir::new().unwrap();
        let clear = png(2, 2, [0, 0, 0, 0]);
        let (result, dest) = run(guard.path(), &[("clear.png", &clear)], false, "Clear.pdf");
        result.expect("a PDF");
        let doc = document(&dest);
        assert_eq!(
            image_stream(&doc, 1).decompressed_content().unwrap(),
            vec![255, 255, 255].repeat(4)
        );
    }

    #[test]
    fn a_baseline_jpeg_is_embedded_as_it_is() {
        let guard = TempDir::new().unwrap();
        let photo = jpeg_bytes(4, 2, None);
        let (result, dest) = run(guard.path(), &[("photo.jpg", &photo)], false, "Photo.pdf");
        result.expect("a PDF");
        let doc = document(&dest);
        let (w, h) = media_box(&doc, 1);
        assert!(
            (w - A4_HEIGHT).abs() < 0.01 && (h - A4_WIDTH).abs() < 0.01,
            "landscape"
        );
        let stream = image_stream(&doc, 1);
        assert_eq!(stream.content, photo, "the JPEG bytes, untouched");
        assert_eq!(
            stream.dict.get(b"Filter").unwrap().as_name().unwrap(),
            b"DCTDecode"
        );
    }

    #[test]
    fn a_turned_jpeg_gets_a_turned_page() {
        let guard = TempDir::new().unwrap();
        let photo = jpeg_bytes(4, 2, Some(6));
        let (result, dest) = run(guard.path(), &[("photo.jpg", &photo)], false, "Photo.pdf");
        result.expect("a PDF");
        let doc = document(&dest);
        let (w, h) = media_box(&doc, 1);
        assert!(
            (w - A4_WIDTH).abs() < 0.01 && (h - A4_HEIGHT).abs() < 0.01,
            "portrait"
        );
        assert_eq!(image_stream(&doc, 1).content, photo);
    }

    #[test]
    fn every_orientation_puts_each_corner_where_the_decoder_does() {
        let corners = [
            Rgba([255, 0, 0, 255]),   // top-left
            Rgba([0, 255, 0, 255]),   // top-right
            Rgba([0, 0, 255, 255]),   // bottom-left
            Rgba([255, 255, 0, 255]), // bottom-right
        ];
        let source = RgbaImage::from_fn(2, 2, |x, y| corners[(y * 2 + x) as usize]);
        let (drawn_w, drawn_h, left, bottom) = (200.0, 300.0, 40.0, 50.0);
        for orientation in [
            Orientation::NoTransforms,
            Orientation::FlipHorizontal,
            Orientation::Rotate180,
            Orientation::FlipVertical,
            Orientation::Rotate90FlipH,
            Orientation::Rotate90,
            Orientation::Rotate270FlipH,
            Orientation::Rotate270,
        ] {
            // The decoded path bakes orientation into the pixels with this same call.
            let mut upright = DynamicImage::from(source.clone());
            upright.apply_orientation(orientation);
            let upright = upright.to_rgba8();
            let (w, h) = if turns_sideways(orientation) {
                (drawn_h, drawn_w)
            } else {
                (drawn_w, drawn_h)
            };
            let [a, b, c, d, e, f] = placement(orientation, w, h, left, bottom);
            for (x, y) in [(0u32, 0u32), (1, 0), (0, 1), (1, 1)] {
                // rasters address the matrix as (s, 1 - t)
                let (s, t) = (x as f32, y as f32);
                let (px, py) = (a * s + c * (1.0 - t) + e, b * s + d * (1.0 - t) + f);
                let shown = ((px - left) / w, 1.0 - (py - bottom) / h);
                assert!(
                    (0.0..=1.0).contains(&shown.0) && (0.0..=1.0).contains(&shown.1),
                    "{orientation:?}: {x},{y} leaves the box at {shown:?}"
                );
                let at = (shown.0.round() as u32, shown.1.round() as u32);
                assert_eq!(
                    upright.get_pixel(at.0, at.1),
                    &corners[(y * 2 + x) as usize],
                    "{orientation:?}: corner {x},{y} lands on {at:?}"
                );
            }
        }
    }

    #[test]
    fn a_page_is_centred_in_its_margins() {
        let guard = TempDir::new().unwrap();
        let wide = png(3, 2, [10, 20, 30, 255]);
        let (result, dest) = run(guard.path(), &[("wide.png", &wide)], false, "Wide.pdf");
        result.expect("a PDF");
        let doc = document(&dest);
        let (w, h) = media_box(&doc, 1);
        let [a, _, _, d, e, f] = content_matrix(&doc, 1);
        let scale = ((w - 2.0 * PAGE_MARGIN) / 3.0).min((h - 2.0 * PAGE_MARGIN) / 2.0);
        let (drawn_w, drawn_h) = (3.0 * scale, 2.0 * scale);
        assert!(
            (a - drawn_w).abs() < 0.01 && (d - drawn_h).abs() < 0.01,
            "upright: {a} {d}"
        );
        assert!(((w - drawn_w) / 2.0 - e).abs() < 0.01, "left margin {e}");
        assert!(((h - drawn_h) / 2.0 - f).abs() < 0.01, "bottom margin {f}");
    }

    #[test]
    fn an_unreadable_image_is_skipped() {
        let guard = TempDir::new().unwrap();
        let good = png(2, 2, [0, 255, 0, 255]);
        let (result, dest) = run(
            guard.path(),
            &[("good.png", &good), ("broken.png", b"not a picture")],
            false,
            "Merged.pdf",
        );
        let summary = result.expect("a PDF from the rest");
        assert_eq!((summary.pages, summary.skipped), (1, 1));
        let doc = document(&dest);
        assert_eq!(doc.get_pages().len(), 1);
    }

    #[test]
    fn nothing_readable_leaves_no_file() {
        let guard = TempDir::new().unwrap();
        let (result, dest) = run(
            guard.path(),
            &[("one.png", b"x"), ("two.png", b"y")],
            false,
            "Merged.pdf",
        );
        assert!(matches!(result, Err(MergeError::NothingReadable)));
        assert!(!dest.exists());
        assert!(!guard.path().join("Merged.pdf.partial").exists());
    }

    #[test]
    fn cancelling_removes_the_partial_file() {
        let guard = TempDir::new().unwrap();
        let (result, dest) = run(
            guard.path(),
            &[("a.png", &png(2, 2, [1, 2, 3, 255]))],
            true,
            "Merged.pdf",
        );
        assert_eq!(
            result.expect("a cancelled merge"),
            MergeSummary {
                cancelled: true,
                ..Default::default()
            }
        );
        assert!(!dest.exists());
        assert!(!guard.path().join("Merged.pdf.partial").exists());
    }

    #[test]
    fn an_existing_destination_is_not_overwritten() {
        let guard = TempDir::new().unwrap();
        let dest = guard.path().join("Merged.pdf");
        fs::write(&dest, "old").unwrap();
        let source = guard.path().join("a.png");
        fs::write(&source, png(2, 2, [1, 2, 3, 255])).unwrap();
        let stop = AtomicBool::new(false);
        let progress = |_: MergeProgress| {};
        let result = merge(
            &[source],
            &dest,
            &MergeOptions {
                cancel: &stop,
                progress: &progress,
            },
        );
        assert!(matches!(result, Err(MergeError::Exists { .. })));
        assert_eq!(fs::read(&dest).unwrap(), b"old");
    }

    #[test]
    fn an_empty_selection_is_an_error() {
        let guard = TempDir::new().unwrap();
        let stop = AtomicBool::new(false);
        let progress = |_: MergeProgress| {};
        let result = merge(
            &[],
            &guard.path().join("Empty.pdf"),
            &MergeOptions {
                cancel: &stop,
                progress: &progress,
            },
        );
        assert!(matches!(result, Err(MergeError::Empty)));
    }

    #[test]
    fn progress_counts_images_and_bytes() {
        let guard = TempDir::new().unwrap();
        let first = png(2, 2, [1, 2, 3, 255]);
        let second = png(3, 3, [4, 5, 6, 255]);
        let path_a = guard.path().join("a.png");
        let path_b = guard.path().join("b.png");
        fs::write(&path_a, &first).unwrap();
        fs::write(&path_b, &second).unwrap();
        let seen = std::sync::Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        let progress = |p: MergeProgress| seen.lock().unwrap().push(p);
        let result = merge(
            &[path_a, path_b],
            &guard.path().join("P.pdf"),
            &MergeOptions {
                cancel: &stop,
                progress: &progress,
            },
        );
        assert_eq!(result.unwrap().pages, 2);
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen.first().unwrap().total, 2);
        assert_eq!(seen.last().unwrap().files, 2);
        assert_eq!(
            seen.last().unwrap().done,
            first.len() as u64 + second.len() as u64
        );
    }
}
