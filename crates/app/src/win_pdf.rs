//! PDF pages for the preview pane and Quick Look. The engine is the private PDFium host
//! (`pdf_host.rs`); Windows.Data.Pdf is no longer used, so pages carry a text layer too.
//! Background threads only.

use std::path::Path;

use arke_core::thumbs::Thumbnail;

use crate::shell::{PdfRender, ShellError};

/// Largest side rendered, whatever the caller asks for (a 4K Quick Look at 200 % stays sane).
const MAX_SIDE: u32 = 4096;

/// Pixel size that fits a `page_w` × `page_h` page (any unit) inside `max`, keeping its aspect
/// ratio. Never 0, never past [`MAX_SIDE`].
pub(crate) fn fit_page(page_w: f32, page_h: f32, max: (u32, u32)) -> (u32, u32) {
    let (mw, mh) = (
        max.0.clamp(1, MAX_SIDE) as f32,
        max.1.clamp(1, MAX_SIDE) as f32,
    );
    let (pw, ph) = (page_w.max(1.), page_h.max(1.));
    let scale = (mw / pw).min(mh / ph);
    let side = |v: f32| ((v * scale).round() as u32).clamp(1, MAX_SIDE);
    (side(pw), side(ph))
}

/// Renders one page and extracts its text layer. The PDF is read by the host, so it must be
/// local content (the caller skips cloud placeholders).
pub(crate) fn render_page(
    path: &Path,
    page: u32,
    max: (u32, u32),
) -> Result<PdfRender, ShellError> {
    let mut session = crate::pdf_session::Session::open(path, None)
        .map_err(|error| ShellError::Host(error.message()))?;
    let pages = session.pages;
    if pages == 0 {
        session.close();
        return Err(ShellError::Unsupported);
    }
    let page = page.min(pages - 1);
    let size = session.page_size(page).map_err(ShellError::Host)?;
    let (width, height) = fit_page(size.width, size.height, max);
    let frame = session
        .render(page, width, height, 0)
        .map_err(ShellError::Host)?;
    let text = session.text(page).ok();
    let labels = session.page_labels().unwrap_or_default();
    let outline = session.outline().unwrap_or_default();
    session.close();
    Ok(PdfRender {
        pages,
        image: Thumbnail {
            width: frame.width,
            height: frame.height,
            rgba: frame.pixels,
        },
        text,
        labels,
        outline,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_fit_the_box() {
        // A4 portrait into a wide box: height-bound.
        assert_eq!(fit_page(595., 842., (1000, 500)), (353, 500));
        // Landscape into a tall box: width-bound.
        assert_eq!(fit_page(842., 595., (400, 1000)), (400, 283));
        // Degenerate input still gives a drawable size, capped at the max side.
        assert_eq!(fit_page(0., 0., (0, 0)), (1, 1));
        assert_eq!(fit_page(10., 20., (100_000, 100_000)), (2048, MAX_SIDE));
    }

    /// A minimal two-page PDF with a correct cross-reference table, page labels and an outline.
    fn tiny_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /D >> 1 << /S /D /P (A-) /St 2 >>] >> /Outlines 5 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] >>",
            "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 1 >>",
            "<< /Title (Start) /Parent 5 0 R /Dest [3 0 R /Fit] >>",
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (ix, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", ix + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// The real PDFium host, on a file in the temp folder.
    #[test]
    fn renders_pages_with_pdfium() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let dir = tmp_dir.path().to_path_buf();
        let path = dir.join("two pages.pdf");
        std::fs::write(&path, tiny_pdf()).unwrap();
        let first = render_page(&path, 0, (400, 400)).unwrap();
        assert_eq!(first.pages, 2);
        assert_eq!((first.image.width, first.image.height), (400, 200));
        assert_eq!(first.image.rgba.len(), 400 * 200 * 4);
        // Page labels and the bookmark tree come from the same host session.
        assert_eq!(first.labels, vec!["1".to_owned(), "A-2".to_owned()]);
        assert_eq!(first.outline.len(), 1);
        assert_eq!(first.outline[0].title, "Start");
        assert_eq!(first.outline[0].page, Some(0));
        // Blank page: white
        assert_eq!(&first.image.rgba[..4], &[255, 255, 255, 255]);
        let second = render_page(&path, 1, (400, 400)).unwrap();
        assert_eq!((second.image.width, second.image.height), (200, 400));
        // Past the end: the last page
        let past = render_page(&path, 9, (400, 400)).unwrap();
        assert_eq!((past.image.width, past.image.height), (200, 400));
        // Not a PDF: an error, not a panic
        std::fs::write(dir.join("bad.pdf"), b"not a pdf").unwrap();
        assert!(render_page(&dir.join("bad.pdf"), 0, (100, 100)).is_err());
    }
}
