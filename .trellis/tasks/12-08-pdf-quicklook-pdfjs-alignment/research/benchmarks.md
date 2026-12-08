# PDF engine benchmarks — 2026-12-08

Task: `12-08-pdf-quicklook-pdfjs-alignment`

Purpose: decide whether "directly use pdf.js" is a credible engine route for Quick Look,
and give the PRD real numbers instead of claims.

## Machine

- Windows 11 Pro 10.0.26100, x64.
- Intel Core i5-14600KF (14 cores / 20 threads), 32 GiB RAM.
- Local NVMe storage.
- Sample: `web/compressed.tracemonkey-pldi-09.pdf` from the pdf.js repository, 14 pages,
  mostly text.

## Candidates

| Candidate | Version | Host |
| --- | --- | --- |
| pdf.js headless | `pdfjs-dist` 6.5.438 (legacy build) | Node 22.23.2 x64 + `@napi-rs/canvas` |
| PDFium | 159.0.8149.0 bundled by `pypdfium2` | CPython binding, same PDFium C API |
| Windows.Data.Pdf | OS component | Not measured here; current engine baseline |

The PDFium benchmark used the `pypdfium2` bundled build (159.0.8149.0). The proposed
payload pin is PDFium 160.0.8193.0 (see `engine-routes.md`); the 160 build only rolls
Chromium/PDFium commits and does not change the renderer, so the comparison stands. The
DLL sizes in this task were measured on the 160.0.8193.0 package.

## Method

Both candidates read the same file from disk, render pages 1–3 at scale 2 (1224×1584
device pixels) and scale 4 (2448×3168), on a cold process, and extract page text once.
Times are wall-clock around `getPage` + `render` + text extraction; PDFium includes
`FPDF_LoadPage` + `FPDF_RenderPageBitmap` + `FPDFText_LoadPage`.

Caveats:

- One text-heavy sample, not a corpus. Scanned/JBIG2/JPEG 2000, transparency and CJK
  documents will shift the numbers.
- PDFium was measured through Python; the C++ API is the same call path, but the binding
  adds small overhead.
- pdf.js first-page time includes font/CMap/WASM initialisation; later pages are warm.
- These are single-run numbers on a desktop, not a statistically controlled benchmark.

## Results

### pdf.js 6.5.438 headless (Node)

| Operation | Scale 2 (1224×1584) | Scale 4 (2448×3168) |
| --- | --- | --- |
| `getDocument` | 57 ms | 57 ms |
| Page 1 render | 511 ms | 477 ms |
| Page 2 render | 79 ms | 66 ms |
| Page 3 render | 23 ms | 26 ms |
| Text items, page 1 | 182 | 182 |

### PDFium 159.0.8149.0

| Operation | Scale 2 (1224×1584) | Scale 4 (2448×3168) |
| --- | --- | --- |
| Open document | 1 ms | 1 ms |
| Page 1 render | 10 ms | 24 ms |
| Page 2 render | 13 ms | 25 ms |
| Page 3 render | 6 ms | 15 ms |
| Text extraction, page 1 | 2 ms (5,087 chars) | 2 ms (5,087 chars) |

## Payload

| Item | Size |
| --- | --- |
| `pdfium.dll` 160.0.8193.0 x64 | 7.50 MiB (3.86 MiB `.tgz`) |
| `pdfium.dll` 160.0.8193.0 ARM64 | 6.75 MiB (3.57 MiB `.tgz`) |
| pdfium.dll imports | `KERNEL32`, `ADVAPI32`, `GDI32`, `USER32` only |
| pdf.js `pdfjs-dist` unpacked | 35.9 MiB |
| pdf.js build + CMaps + fonts + WASM, pruned | ~7.2 MiB |
| `@napi-rs/canvas` win32-x64 | 37.1 MiB |
| Node 22.23.2 `node.exe` | 83.0 MiB |
| Practical pdf.js headless bundle | ~125 MiB |

## Read

- The first-page latency difference is not noise: ~0.5 s for pdf.js headless versus
  ~10–25 ms for PDFium on the same page. A PDF host process can hide part of it by
  pre-warming, but every new document pays the pdf.js/font/WASM cost.
- Page 2+ pdf.js rendering is competitive (23–79 ms), so the gap is startup, not
  throughput. That matters for Quick Look, where the first page is the product.
- PDFium's open/document-local state and 7 ms text extraction make a page-at-a-time
  session cheap; pdf.js headless must keep a Node process and its canvas alive to avoid
  paying the cold cost again.
- Bundle size is the second hard constraint: PDFium is smaller than the existing VLC
  payload; pdf.js headless is larger than the whole current `arke.exe`.

## Reproduce

The probe scripts used here are not part of the repository. To repeat:

1. pdf.js: `npm install pdfjs-dist@6.5.438 @napi-rs/canvas`, then call
   `getDocument({ data, cMapUrl, standardFontDataUrl, wasmUrl, disableFontFace: true,
   isOffscreenCanvasSupported: false, isImageDecoderSupported: false })`, create an
   `@napi-rs/canvas` canvas at `page.getViewport({ scale })`, await
   `page.render(...).promise`, time it.
2. PDFium: `pip install pypdfium2`, `PdfDocument(path)`, `page.render(scale=...)`,
   `page.get_textpage().get_text_range()`.
