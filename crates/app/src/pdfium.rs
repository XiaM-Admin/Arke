//! A small, explicit PDFium FFI surface: documents, pages, text, links, outlines and metadata.
//!
//! Only the host process calls these functions. PDFium is not thread-safe, so every value here
//! is used from the host's single request loop. The DLL is loaded by `pdf_runtime` from a
//! verified private directory with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`.

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::{CString, c_char, c_int, c_uint, c_ulong, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LoadLibraryExW,
};
use windows::core::PCSTR;

pub(crate) type FPDF_DOCUMENT = *mut c_void;
pub(crate) type FPDF_PAGE = *mut c_void;
pub(crate) type FPDF_TEXTPAGE = *mut c_void;
pub(crate) type FPDF_BITMAP = *mut c_void;
pub(crate) type FPDF_BOOKMARK = *mut c_void;
pub(crate) type FPDF_DEST = *mut c_void;
pub(crate) type FPDF_LINK = *mut c_void;
pub(crate) type FPDF_ACTION = *mut c_void;
pub(crate) type FPDF_SCHHANDLE = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FS_SIZEF {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FS_RECTF {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FS_QUADPOINTSF {
    pub(crate) x1: f32,
    pub(crate) y1: f32,
    pub(crate) x2: f32,
    pub(crate) y2: f32,
    pub(crate) x3: f32,
    pub(crate) y3: f32,
    pub(crate) x4: f32,
    pub(crate) y4: f32,
}

pub(crate) const FPDF_ANNOT: c_int = 0x01;
pub(crate) const FPDF_LCD_TEXT: c_int = 0x02;
pub(crate) const FPDF_BITMAP_BGRA: c_int = 4;
pub(crate) const FPDF_MATCHCASE: c_ulong = 0x01;
pub(crate) const FPDF_MATCHWHOLEWORD: c_ulong = 0x02;

/// Largest page box (device pixels) PDFium is asked to lay a page out in; a window render
/// still only allocates its window.
const MAX_PAGE_SIDE: u32 = 16384;
/// Most pixels a window render may produce (24 M px = 96 MB BGRA).
const MAX_WINDOW_PIXELS: usize = 24 * 1024 * 1024;

type FnInitLibrary = unsafe extern "system" fn();
type FnDestroyLibrary = unsafe extern "system" fn();
type FnGetLastError = unsafe extern "system" fn() -> c_ulong;
type FnLoadMemDocument =
    unsafe extern "system" fn(*const c_void, usize, *const c_char) -> FPDF_DOCUMENT;
type FnCloseDocument = unsafe extern "system" fn(FPDF_DOCUMENT);
type FnGetPageCount = unsafe extern "system" fn(FPDF_DOCUMENT) -> c_int;
type FnGetPageSizeByIndexF =
    unsafe extern "system" fn(FPDF_DOCUMENT, c_int, *mut FS_SIZEF) -> c_int;
type FnLoadPage = unsafe extern "system" fn(FPDF_DOCUMENT, c_int) -> FPDF_PAGE;
type FnClosePage = unsafe extern "system" fn(FPDF_PAGE);
type FnGetPageRotation = unsafe extern "system" fn(FPDF_PAGE) -> c_int;
type FnGetPageWidthF = unsafe extern "system" fn(FPDF_PAGE) -> f32;
type FnGetPageHeightF = unsafe extern "system" fn(FPDF_PAGE) -> f32;
type FnGetPageBoundingBox = unsafe extern "system" fn(FPDF_PAGE, *mut FS_RECTF) -> c_int;
type FnPageGetMediaBox =
    unsafe extern "system" fn(FPDF_PAGE, *mut f32, *mut f32, *mut f32, *mut f32) -> c_int;
type FnBitmapCreateEx =
    unsafe extern "system" fn(c_int, c_int, c_int, *mut c_void, c_int) -> FPDF_BITMAP;
type FnBitmapDestroy = unsafe extern "system" fn(FPDF_BITMAP);
type FnBitmapFillRect = unsafe extern "system" fn(FPDF_BITMAP, c_int, c_int, c_int, c_int, u32);
type FnRenderPageBitmap =
    unsafe extern "system" fn(FPDF_BITMAP, FPDF_PAGE, c_int, c_int, c_int, c_int, c_int, c_int);
type FnGetDocPermissions = unsafe extern "system" fn(FPDF_DOCUMENT) -> c_ulong;
type FnGetDocUserPermissions = unsafe extern "system" fn(FPDF_DOCUMENT) -> c_ulong;
type FnGetMetaText =
    unsafe extern "system" fn(FPDF_DOCUMENT, *const c_char, *mut c_void, c_ulong) -> c_ulong;
type FnGetPageLabel =
    unsafe extern "system" fn(FPDF_DOCUMENT, c_int, *mut c_void, c_ulong) -> c_ulong;

type FnTextLoadPage = unsafe extern "system" fn(FPDF_PAGE) -> FPDF_TEXTPAGE;
type FnTextClosePage = unsafe extern "system" fn(FPDF_TEXTPAGE);
type FnTextCountChars = unsafe extern "system" fn(FPDF_TEXTPAGE) -> c_int;
type FnTextGetUnicode = unsafe extern "system" fn(FPDF_TEXTPAGE, c_int) -> c_uint;
type FnTextGetCharBox = unsafe extern "system" fn(
    FPDF_TEXTPAGE,
    c_int,
    *mut f64,
    *mut f64,
    *mut f64,
    *mut f64,
) -> c_int;
type FnTextGetCharOrigin =
    unsafe extern "system" fn(FPDF_TEXTPAGE, c_int, *mut f64, *mut f64) -> c_int;
type FnTextGetFontSize = unsafe extern "system" fn(FPDF_TEXTPAGE, c_int) -> f64;
type FnTextGetText = unsafe extern "system" fn(FPDF_TEXTPAGE, c_int, c_int, *mut u16) -> c_int;
type FnTextCountRects = unsafe extern "system" fn(FPDF_TEXTPAGE, c_int, c_int) -> c_int;
type FnTextGetRect = unsafe extern "system" fn(
    FPDF_TEXTPAGE,
    c_int,
    *mut f64,
    *mut f64,
    *mut f64,
    *mut f64,
) -> c_int;
type FnTextGetCharIndexAtPos =
    unsafe extern "system" fn(FPDF_TEXTPAGE, f64, f64, f64, f64) -> c_int;
type FnTextGetBoundedText =
    unsafe extern "system" fn(FPDF_TEXTPAGE, f64, f64, f64, f64, *mut u16, c_int) -> c_int;
type FnTextFindStart =
    unsafe extern "system" fn(FPDF_TEXTPAGE, *const u16, c_ulong, c_int) -> FPDF_SCHHANDLE;
type FnTextFindNext = unsafe extern "system" fn(FPDF_SCHHANDLE) -> c_int;
type FnTextGetSchResultIndex = unsafe extern "system" fn(FPDF_SCHHANDLE) -> c_int;
type FnTextGetSchCount = unsafe extern "system" fn(FPDF_SCHHANDLE) -> c_int;
type FnTextFindClose = unsafe extern "system" fn(FPDF_SCHHANDLE);

type FnLinkEnumerate = unsafe extern "system" fn(FPDF_PAGE, *mut c_int, *mut FPDF_LINK) -> c_int;
type FnLinkGetAnnotRect = unsafe extern "system" fn(FPDF_LINK, *mut FS_RECTF) -> c_int;
type FnLinkGetQuadPoints = unsafe extern "system" fn(FPDF_LINK, *mut FS_QUADPOINTSF) -> c_int;
type FnLinkGetDest = unsafe extern "system" fn(FPDF_DOCUMENT, FPDF_LINK) -> FPDF_DEST;
type FnLinkGetAction = unsafe extern "system" fn(FPDF_LINK) -> FPDF_ACTION;
type FnActionGetURIPath =
    unsafe extern "system" fn(FPDF_DOCUMENT, FPDF_ACTION, *mut c_void, c_ulong) -> c_ulong;
type FnDestGetPageIndex = unsafe extern "system" fn(FPDF_DOCUMENT, FPDF_DEST) -> c_int;

type FnBookmarkGetFirstChild =
    unsafe extern "system" fn(FPDF_DOCUMENT, FPDF_BOOKMARK) -> FPDF_BOOKMARK;
type FnBookmarkGetNextSibling =
    unsafe extern "system" fn(FPDF_DOCUMENT, FPDF_BOOKMARK) -> FPDF_BOOKMARK;
type FnBookmarkGetTitle = unsafe extern "system" fn(FPDF_BOOKMARK, *mut c_void, c_ulong) -> c_ulong;
type FnBookmarkGetDest = unsafe extern "system" fn(FPDF_DOCUMENT, FPDF_BOOKMARK) -> FPDF_DEST;

#[derive(Clone, Copy)]
struct Api {
    init_library: FnInitLibrary,
    destroy_library: FnDestroyLibrary,
    get_last_error: FnGetLastError,
    load_mem_document: FnLoadMemDocument,
    close_document: FnCloseDocument,
    get_page_count: FnGetPageCount,
    get_page_size_by_index: FnGetPageSizeByIndexF,
    load_page: FnLoadPage,
    close_page: FnClosePage,
    get_page_rotation: FnGetPageRotation,
    get_page_width: FnGetPageWidthF,
    get_page_height: FnGetPageHeightF,
    get_page_bounding_box: FnGetPageBoundingBox,
    page_get_media_box: FnPageGetMediaBox,
    bitmap_create_ex: FnBitmapCreateEx,
    bitmap_destroy: FnBitmapDestroy,
    bitmap_fill_rect: FnBitmapFillRect,
    render_page_bitmap: FnRenderPageBitmap,
    get_doc_permissions: FnGetDocPermissions,
    get_doc_user_permissions: FnGetDocUserPermissions,
    get_meta_text: FnGetMetaText,
    get_page_label: FnGetPageLabel,
    text_load_page: FnTextLoadPage,
    text_close_page: FnTextClosePage,
    text_count_chars: FnTextCountChars,
    text_get_unicode: FnTextGetUnicode,
    text_get_char_box: FnTextGetCharBox,
    text_get_char_origin: FnTextGetCharOrigin,
    text_get_font_size: FnTextGetFontSize,
    text_get_text: FnTextGetText,
    text_count_rects: FnTextCountRects,
    text_get_rect: FnTextGetRect,
    text_get_char_index_at_pos: FnTextGetCharIndexAtPos,
    text_get_bounded_text: FnTextGetBoundedText,
    text_find_start: FnTextFindStart,
    text_find_next: FnTextFindNext,
    text_get_sch_result_index: FnTextGetSchResultIndex,
    text_get_sch_count: FnTextGetSchCount,
    text_find_close: FnTextFindClose,
    link_enumerate: FnLinkEnumerate,
    link_get_annot_rect: FnLinkGetAnnotRect,
    link_get_quad_points: FnLinkGetQuadPoints,
    link_get_dest: FnLinkGetDest,
    link_get_action: FnLinkGetAction,
    action_get_uri_path: FnActionGetURIPath,
    dest_get_page_index: FnDestGetPageIndex,
    bookmark_get_first_child: FnBookmarkGetFirstChild,
    bookmark_get_next_sibling: FnBookmarkGetNextSibling,
    bookmark_get_title: FnBookmarkGetTitle,
    bookmark_get_dest: FnBookmarkGetDest,
}

pub(crate) struct Pdfium {
    module: isize,
    api: Api,
}

// The host is single-threaded; the handle and the function pointers are process-wide constants.
// `OnceLock` needs Sync, and nothing in PDFium itself is shared between threads here.
unsafe impl Send for Pdfium {}
unsafe impl Sync for Pdfium {}

impl Pdfium {
    pub(crate) fn load(dir: &Path, dll_name: &str) -> Result<&'static Pdfium, String> {
        static CELL: OnceLock<Result<Pdfium, String>> = OnceLock::new();
        match CELL.get_or_init(|| unsafe { Self::load_once(dir, dll_name) }) {
            Ok(pdfium) => Ok(pdfium),
            Err(error) => Err(error.clone()),
        }
    }

    unsafe fn load_once(dir: &Path, dll_name: &str) -> Result<Self, String> {
        let path = dir.join(dll_name);
        let name: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let module = unsafe {
            LoadLibraryExW(
                windows::core::PCWSTR(name.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        }
        .map_err(|e| format!("load {}: {e}", path.display()))?;
        let handle = module.0;

        macro_rules! symbol {
            ($name:literal, $ty:ty) => {{
                let name = concat!($name, "\0");
                let proc = unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }
                    .ok_or_else(|| format!("{} exports no {}", path.display(), $name))?;
                unsafe { std::mem::transmute_copy::<_, $ty>(&proc) }
            }};
        }

        let api = Api {
            init_library: symbol!("FPDF_InitLibrary", FnInitLibrary),
            destroy_library: symbol!("FPDF_DestroyLibrary", FnDestroyLibrary),
            get_last_error: symbol!("FPDF_GetLastError", FnGetLastError),
            load_mem_document: symbol!("FPDF_LoadMemDocument64", FnLoadMemDocument),
            close_document: symbol!("FPDF_CloseDocument", FnCloseDocument),
            get_page_count: symbol!("FPDF_GetPageCount", FnGetPageCount),
            get_page_size_by_index: symbol!("FPDF_GetPageSizeByIndexF", FnGetPageSizeByIndexF),
            load_page: symbol!("FPDF_LoadPage", FnLoadPage),
            close_page: symbol!("FPDF_ClosePage", FnClosePage),
            get_page_rotation: symbol!("FPDFPage_GetRotation", FnGetPageRotation),
            get_page_width: symbol!("FPDF_GetPageWidthF", FnGetPageWidthF),
            get_page_height: symbol!("FPDF_GetPageHeightF", FnGetPageHeightF),
            get_page_bounding_box: symbol!("FPDF_GetPageBoundingBox", FnGetPageBoundingBox),
            page_get_media_box: symbol!("FPDFPage_GetMediaBox", FnPageGetMediaBox),
            bitmap_create_ex: symbol!("FPDFBitmap_CreateEx", FnBitmapCreateEx),
            bitmap_destroy: symbol!("FPDFBitmap_Destroy", FnBitmapDestroy),
            bitmap_fill_rect: symbol!("FPDFBitmap_FillRect", FnBitmapFillRect),
            render_page_bitmap: symbol!("FPDF_RenderPageBitmap", FnRenderPageBitmap),
            get_doc_permissions: symbol!("FPDF_GetDocPermissions", FnGetDocPermissions),
            get_doc_user_permissions: symbol!(
                "FPDF_GetDocUserPermissions",
                FnGetDocUserPermissions
            ),
            get_meta_text: symbol!("FPDF_GetMetaText", FnGetMetaText),
            get_page_label: symbol!("FPDF_GetPageLabel", FnGetPageLabel),
            text_load_page: symbol!("FPDFText_LoadPage", FnTextLoadPage),
            text_close_page: symbol!("FPDFText_ClosePage", FnTextClosePage),
            text_count_chars: symbol!("FPDFText_CountChars", FnTextCountChars),
            text_get_unicode: symbol!("FPDFText_GetUnicode", FnTextGetUnicode),
            text_get_char_box: symbol!("FPDFText_GetCharBox", FnTextGetCharBox),
            text_get_char_origin: symbol!("FPDFText_GetCharOrigin", FnTextGetCharOrigin),
            text_get_font_size: symbol!("FPDFText_GetFontSize", FnTextGetFontSize),
            text_get_text: symbol!("FPDFText_GetText", FnTextGetText),
            text_count_rects: symbol!("FPDFText_CountRects", FnTextCountRects),
            text_get_rect: symbol!("FPDFText_GetRect", FnTextGetRect),
            text_get_char_index_at_pos: symbol!(
                "FPDFText_GetCharIndexAtPos",
                FnTextGetCharIndexAtPos
            ),
            text_get_bounded_text: symbol!("FPDFText_GetBoundedText", FnTextGetBoundedText),
            text_find_start: symbol!("FPDFText_FindStart", FnTextFindStart),
            text_find_next: symbol!("FPDFText_FindNext", FnTextFindNext),
            text_get_sch_result_index: symbol!(
                "FPDFText_GetSchResultIndex",
                FnTextGetSchResultIndex
            ),
            text_get_sch_count: symbol!("FPDFText_GetSchCount", FnTextGetSchCount),
            text_find_close: symbol!("FPDFText_FindClose", FnTextFindClose),
            link_enumerate: symbol!("FPDFLink_Enumerate", FnLinkEnumerate),
            link_get_annot_rect: symbol!("FPDFLink_GetAnnotRect", FnLinkGetAnnotRect),
            link_get_quad_points: symbol!("FPDFLink_GetQuadPoints", FnLinkGetQuadPoints),
            link_get_dest: symbol!("FPDFLink_GetDest", FnLinkGetDest),
            link_get_action: symbol!("FPDFLink_GetAction", FnLinkGetAction),
            action_get_uri_path: symbol!("FPDFAction_GetURIPath", FnActionGetURIPath),
            dest_get_page_index: symbol!("FPDFDest_GetDestPageIndex", FnDestGetPageIndex),
            bookmark_get_first_child: symbol!(
                "FPDFBookmark_GetFirstChild",
                FnBookmarkGetFirstChild
            ),
            bookmark_get_next_sibling: symbol!(
                "FPDFBookmark_GetNextSibling",
                FnBookmarkGetNextSibling
            ),
            bookmark_get_title: symbol!("FPDFBookmark_GetTitle", FnBookmarkGetTitle),
            bookmark_get_dest: symbol!("FPDFBookmark_GetDest", FnBookmarkGetDest),
        };
        unsafe { (api.init_library)() };
        Ok(Self {
            module: handle as isize,
            api,
        })
    }

    pub(crate) fn open(
        &'static self,
        bytes: Vec<u8>,
        password: Option<&str>,
    ) -> Result<Document, PdfError> {
        let password = password.map(|value| CString::new(value).unwrap_or_default());
        let ptr = password
            .as_ref()
            .map_or(std::ptr::null(), |value| value.as_ptr());
        let handle =
            unsafe { (self.api.load_mem_document)(bytes.as_ptr().cast(), bytes.len(), ptr) };
        if handle.is_null() {
            let code = unsafe { (self.api.get_last_error)() };
            return Err(PdfError::from_code(code));
        }
        let page_count = unsafe { (self.api.get_page_count)(handle) }.max(0) as u32;
        Ok(Document {
            pdfium: self,
            handle,
            bytes,
            page_count,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PdfError {
    Password,
    Format,
    Security,
    Unknown(u32),
}

impl PdfError {
    fn from_code(code: c_ulong) -> Self {
        match code {
            1 => Self::Unknown(1), // FPDF_ERR_UNKNOWN
            2 => Self::Unknown(2), // FPDF_ERR_FILE
            3 => Self::Format,
            4 => Self::Password,
            5 => Self::Security,
            other => Self::Unknown(other),
        }
    }

    pub(crate) fn message(self) -> String {
        match self {
            Self::Password => "password required or incorrect".into(),
            Self::Format => "not a PDF or a damaged PDF".into(),
            Self::Security => "the PDF uses an unsupported security handler".into(),
            Self::Unknown(code) => format!("PDF engine error {code}"),
        }
    }
}

pub(crate) struct Document {
    pdfium: &'static Pdfium,
    handle: FPDF_DOCUMENT,
    /// PDFium does not copy the buffer; it must outlive the document.
    bytes: Vec<u8>,
    page_count: u32,
}

impl Document {
    pub(crate) fn page_count(&self) -> u32 {
        self.page_count
    }

    pub(crate) fn permissions(&self) -> (u32, u32) {
        let owner = unsafe { (self.pdfium.api.get_doc_permissions)(self.handle) };
        let user = unsafe { (self.pdfium.api.get_doc_user_permissions)(self.handle) };
        (owner, user)
    }

    pub(crate) fn page_size(&self, index: u32) -> Option<(f32, f32)> {
        let mut size = FS_SIZEF::default();
        let ok = unsafe {
            (self.pdfium.api.get_page_size_by_index)(self.handle, index as c_int, &mut size)
        };
        (ok != 0).then_some((size.width, size.height))
    }

    pub(crate) fn page(&self, index: u32) -> Option<Page<'_>> {
        let handle = unsafe { (self.pdfium.api.load_page)(self.handle, index as c_int) };
        if handle.is_null() {
            return None;
        }
        Some(Page {
            pdfium: self.pdfium,
            doc: self.handle,
            handle,
            _document: std::marker::PhantomData,
        })
    }

    pub(crate) fn meta(&self, tag: &str) -> String {
        let Ok(name) = CString::new(tag) else {
            return String::new();
        };
        utf16_c_string(|buffer, len| unsafe {
            (self.pdfium.api.get_meta_text)(self.handle, name.as_ptr(), buffer, len)
        })
    }

    pub(crate) fn page_label(&self, index: u32) -> String {
        utf16_c_string(|buffer, len| unsafe {
            (self.pdfium.api.get_page_label)(self.handle, index as c_int, buffer, len)
        })
    }

    pub(crate) fn page_labels(&self) -> Vec<String> {
        (0..self.page_count)
            .map(|index| self.page_label(index))
            .collect()
    }

    pub(crate) fn outline(&self) -> Vec<OutlineItem> {
        let mut items = Vec::new();
        let mut next = unsafe {
            (self.pdfium.api.bookmark_get_first_child)(self.handle, std::ptr::null_mut())
        };
        while !next.is_null() {
            if let Some(item) = self.bookmark(next, 0) {
                items.push(item);
            }
            next = unsafe { (self.pdfium.api.bookmark_get_next_sibling)(self.handle, next) };
        }
        items
    }

    fn bookmark(&self, bookmark: FPDF_BOOKMARK, depth: u32) -> Option<OutlineItem> {
        if depth > 32 {
            return None;
        }
        let title = utf16_c_string(|buffer, len| unsafe {
            (self.pdfium.api.bookmark_get_title)(bookmark, buffer, len)
        });
        let dest = unsafe { (self.pdfium.api.bookmark_get_dest)(self.handle, bookmark) };
        let page = (!dest.is_null())
            .then(|| unsafe { (self.pdfium.api.dest_get_page_index)(self.handle, dest) });
        let mut children = Vec::new();
        let mut next = unsafe { (self.pdfium.api.bookmark_get_first_child)(self.handle, bookmark) };
        while !next.is_null() {
            if let Some(child) = self.bookmark(next, depth + 1) {
                children.push(child);
            }
            next = unsafe { (self.pdfium.api.bookmark_get_next_sibling)(self.handle, next) };
        }
        Some(OutlineItem {
            title,
            page: page.filter(|index| *index >= 0).map(|index| index as u32),
            children,
        })
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        unsafe { (self.pdfium.api.close_document)(self.handle) };
    }
}

pub(crate) struct Page<'a> {
    pdfium: &'static Pdfium,
    doc: FPDF_DOCUMENT,
    handle: FPDF_PAGE,
    #[allow(dead_code)]
    _document: std::marker::PhantomData<&'a Document>,
}

impl Page<'_> {
    pub(crate) fn rotation(&self) -> i32 {
        unsafe { (self.pdfium.api.get_page_rotation)(self.handle) }
    }

    pub(crate) fn size(&self) -> (f32, f32) {
        let width = unsafe { (self.pdfium.api.get_page_width)(self.handle) };
        let height = unsafe { (self.pdfium.api.get_page_height)(self.handle) };
        (width.max(1.0), height.max(1.0))
    }

    pub(crate) fn media_box(&self) -> Option<(f32, f32, f32, f32)> {
        let mut left = 0.0;
        let mut bottom = 0.0;
        let mut right = 0.0;
        let mut top = 0.0;
        let ok = unsafe {
            (self.pdfium.api.page_get_media_box)(
                self.handle,
                &mut left,
                &mut bottom,
                &mut right,
                &mut top,
            )
        };
        (ok != 0).then_some((left, bottom, right, top))
    }

    pub(crate) fn bounding_box(&self) -> Option<FS_RECTF> {
        let mut rect = FS_RECTF::default();
        let ok = unsafe { (self.pdfium.api.get_page_bounding_box)(self.handle, &mut rect) };
        (ok != 0).then_some(rect)
    }

    /// Renders the page into a tightly packed BGRA buffer. `rotate` is the user's rotation on
    /// top of the page's own `/Rotate` (PDFium applies the page rotation itself).
    pub(crate) fn render(&self, width: u32, height: u32, rotate: i32) -> Option<Render> {
        self.render_area((width, height), (0, 0, width, height), rotate)
    }

    /// Renders only `window` (device pixels, inside the page) of a page laid out in `page`.
    /// The bitmap is the window, so a page zoomed past the whole-page budget can still be
    /// sharp: PDFium scales the page into `page` and starts drawing at the window's negative
    /// offset, the device clipping to the window.
    pub(crate) fn render_window(
        &self,
        page: (u32, u32),
        window: (u32, u32, u32, u32),
        rotate: i32,
    ) -> Option<Render> {
        self.render_area(page, window, rotate)
    }

    fn render_area(
        &self,
        page: (u32, u32),
        window: (u32, u32, u32, u32),
        rotate: i32,
    ) -> Option<Render> {
        let (page_w, page_h) = page;
        let (x, y, width, height) = window;
        if page_w == 0
            || page_h == 0
            || page_w > MAX_PAGE_SIDE
            || page_h > MAX_PAGE_SIDE
            || width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || x.checked_add(width)? > page_w
            || y.checked_add(height)? > page_h
            || usize::try_from(width).ok()? * usize::try_from(height).ok()? > MAX_WINDOW_PIXELS
        {
            return None;
        }
        let start = (-c_int::try_from(x).ok()?, -c_int::try_from(y).ok()?);
        let stride = width.saturating_mul(4);
        let mut pixels = vec![0u8; stride as usize * height as usize];
        // SAFETY: the bitmap wraps `pixels`, which outlives this call and holds `stride *
        // height` bytes; PDFium only writes inside that buffer.
        let bitmap = unsafe {
            (self.pdfium.api.bitmap_create_ex)(
                width as c_int,
                height as c_int,
                FPDF_BITMAP_BGRA,
                pixels.as_mut_ptr().cast(),
                stride as c_int,
            )
        };
        if bitmap.is_null() {
            return None;
        }
        // SAFETY: `bitmap` is a live PDFium bitmap of `width` × `height`, the page handle and
        // document belong to this `Page`, and the bitmap is destroyed before `pixels` drops.
        unsafe {
            (self.pdfium.api.bitmap_fill_rect)(
                bitmap,
                0,
                0,
                width as c_int,
                height as c_int,
                0xffff_ffff,
            );
            (self.pdfium.api.render_page_bitmap)(
                bitmap,
                self.handle,
                start.0,
                start.1,
                c_int::try_from(page_w).ok()?,
                c_int::try_from(page_h).ok()?,
                rotate,
                FPDF_ANNOT | FPDF_LCD_TEXT,
            );
            (self.pdfium.api.bitmap_destroy)(bitmap);
        }
        Some(Render {
            width,
            height,
            stride,
            pixels,
        })
    }

    pub(crate) fn text(&self) -> Option<TextPage<'_>> {
        let handle = unsafe { (self.pdfium.api.text_load_page)(self.handle) };
        (!handle.is_null()).then_some(TextPage {
            pdfium: self.pdfium,
            handle,
            _page: std::marker::PhantomData,
        })
    }

    pub(crate) fn links(&self) -> Vec<LinkRect> {
        let mut links = Vec::new();
        let mut start = 0;
        loop {
            let mut link = std::ptr::null_mut();
            let ok =
                unsafe { (self.pdfium.api.link_enumerate)(self.handle, &mut start, &mut link) };
            if ok == 0 || link.is_null() {
                break;
            }
            let mut rect = FS_RECTF::default();
            if unsafe { (self.pdfium.api.link_get_annot_rect)(link, &mut rect) } == 0 {
                continue;
            }
            let mut quad = FS_QUADPOINTSF::default();
            let has_quad = unsafe { (self.pdfium.api.link_get_quad_points)(link, &mut quad) } != 0;
            let dest = unsafe { (self.pdfium.api.link_get_dest)(self.doc, link) };
            let page = (!dest.is_null())
                .then(|| unsafe { (self.pdfium.api.dest_get_page_index)(self.doc, dest) });
            let action = unsafe { (self.pdfium.api.link_get_action)(link) };
            let uri = if action.is_null() {
                String::new()
            } else {
                utf8_c_string(|buffer, len| unsafe {
                    (self.pdfium.api.action_get_uri_path)(self.doc, action, buffer, len)
                })
            };
            links.push(LinkRect {
                rect,
                quad: has_quad.then_some(quad),
                page: page.filter(|index| *index >= 0).map(|index| index as u32),
                uri,
            });
        }
        links
    }
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        unsafe { (self.pdfium.api.close_page)(self.handle) };
    }
}

pub(crate) struct TextPage<'a> {
    pdfium: &'static Pdfium,
    handle: FPDF_TEXTPAGE,
    _page: std::marker::PhantomData<&'a Page<'a>>,
}

impl TextPage<'_> {
    pub(crate) fn chars(&self) -> Vec<CharBox> {
        let count = unsafe { (self.pdfium.api.text_count_chars)(self.handle) }.max(0);
        let mut chars = Vec::with_capacity(count as usize);
        for index in 0..count {
            let unicode = unsafe { (self.pdfium.api.text_get_unicode)(self.handle, index) };
            let mut left = 0.0;
            let mut right = 0.0;
            let mut bottom = 0.0;
            let mut top = 0.0;
            let ok = unsafe {
                (self.pdfium.api.text_get_char_box)(
                    self.handle,
                    index,
                    &mut left,
                    &mut right,
                    &mut bottom,
                    &mut top,
                )
            };
            if ok == 0 {
                continue;
            }
            let mut x = 0.0;
            let mut y = 0.0;
            let _ = unsafe {
                (self.pdfium.api.text_get_char_origin)(self.handle, index, &mut x, &mut y)
            };
            let size = unsafe { (self.pdfium.api.text_get_font_size)(self.handle, index) };
            chars.push(CharBox {
                index,
                unicode,
                left: left as f32,
                top: top as f32,
                right: right as f32,
                bottom: bottom as f32,
                x: x as f32,
                y: y as f32,
                size: size as f32,
            });
        }
        chars
    }

    pub(crate) fn text(&self) -> String {
        let count = unsafe { (self.pdfium.api.text_count_chars)(self.handle) }.max(0);
        if count == 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; count as usize + 1];
        let written =
            unsafe { (self.pdfium.api.text_get_text)(self.handle, 0, count, buffer.as_mut_ptr()) }
                .max(0) as usize;
        buffer.truncate(written.min(buffer.len()));
        trim_utf16(&buffer)
    }

    pub(crate) fn rects(&self, start: i32, count: i32) -> Vec<FS_RECTF> {
        let total = unsafe { (self.pdfium.api.text_count_rects)(self.handle, start, count) };
        if total <= 0 {
            return Vec::new();
        }
        (0..total)
            .filter_map(|index| {
                let mut left = 0.0;
                let mut top = 0.0;
                let mut right = 0.0;
                let mut bottom = 0.0;
                let ok = unsafe {
                    (self.pdfium.api.text_get_rect)(
                        self.handle,
                        index,
                        &mut left,
                        &mut top,
                        &mut right,
                        &mut bottom,
                    )
                };
                (ok != 0).then_some(FS_RECTF {
                    left: left as f32,
                    top: top as f32,
                    right: right as f32,
                    bottom: bottom as f32,
                })
            })
            .collect()
    }

    pub(crate) fn find(&self, query: &str, flags: c_ulong, start: i32) -> Option<FindMatch> {
        let mut query: Vec<u16> = query.encode_utf16().collect();
        query.push(0);
        let handle =
            unsafe { (self.pdfium.api.text_find_start)(self.handle, query.as_ptr(), flags, start) };
        if handle.is_null() {
            return None;
        }
        let found = unsafe { (self.pdfium.api.text_find_next)(handle) };
        let result = if found != 0 {
            Some(FindMatch {
                index: unsafe { (self.pdfium.api.text_get_sch_result_index)(handle) },
                count: unsafe { (self.pdfium.api.text_get_sch_count)(handle) },
            })
        } else {
            None
        };
        unsafe { (self.pdfium.api.text_find_close)(handle) };
        result
    }

    pub(crate) fn char_index_at(&self, x: f32, y: f32, tolerance: f32) -> i32 {
        unsafe {
            (self.pdfium.api.text_get_char_index_at_pos)(
                self.handle,
                x as f64,
                y as f64,
                tolerance as f64,
                tolerance as f64,
            )
        }
    }

    pub(crate) fn bounded_text(&self, rect: FS_RECTF) -> String {
        let mut buffer = vec![0u16; 4096];
        let written = unsafe {
            (self.pdfium.api.text_get_bounded_text)(
                self.handle,
                rect.left as f64,
                rect.top as f64,
                rect.right as f64,
                rect.bottom as f64,
                buffer.as_mut_ptr(),
                buffer.len() as c_int,
            )
        }
        .max(0) as usize;
        buffer.truncate(written.min(buffer.len()));
        trim_utf16(&buffer)
    }
}

impl Drop for TextPage<'_> {
    fn drop(&mut self) {
        unsafe { (self.pdfium.api.text_close_page)(self.handle) };
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Render {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) stride: u32,
    pub(crate) pixels: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(crate) struct CharBox {
    pub(crate) index: i32,
    pub(crate) unicode: u32,
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) size: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct FindMatch {
    pub(crate) index: i32,
    pub(crate) count: i32,
}

#[derive(Clone, Debug)]
pub(crate) struct LinkRect {
    pub(crate) rect: FS_RECTF,
    pub(crate) quad: Option<FS_QUADPOINTSF>,
    pub(crate) page: Option<u32>,
    pub(crate) uri: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct OutlineItem {
    pub(crate) title: String,
    pub(crate) page: Option<u32>,
    #[serde(default)]
    pub(crate) children: Vec<OutlineItem>,
}

fn utf16_c_string(mut call: impl FnMut(*mut c_void, c_ulong) -> c_ulong) -> String {
    let bytes = call(std::ptr::null_mut(), 0);
    if bytes == 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2) + 1];
    let reported = call(buffer.as_mut_ptr().cast(), (buffer.len() * 2) as c_ulong);
    if reported == 0 {
        return String::new();
    }
    let units = (reported as usize).div_ceil(2).min(buffer.len());
    buffer.truncate(units);
    trim_utf16(&buffer)
}

fn utf8_c_string(mut call: impl FnMut(*mut c_void, c_ulong) -> c_ulong) -> String {
    let bytes = call(std::ptr::null_mut(), 0);
    if bytes == 0 {
        return String::new();
    }
    let mut buffer = vec![0u8; bytes as usize + 1];
    let reported = call(buffer.as_mut_ptr().cast(), buffer.len() as c_ulong);
    if reported == 0 {
        return String::new();
    }
    buffer.truncate((reported as usize).min(buffer.len()));
    if let Some(last) = buffer.last() {
        if *last == 0 {
            buffer.pop();
        }
    }
    String::from_utf8_lossy(&buffer).into_owned()
}

fn trim_utf16(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}
