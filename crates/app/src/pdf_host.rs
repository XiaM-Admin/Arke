//! The `--pdf-host` child process: PDFium lives here, one JSON request at a time.
//!
//! The parent process never loads the PDF DLL. Requests carry document handles assigned here;
//! frames are written to a private temp file and named in the reply so a 32 MB page never has to
//! cross the pipe as base64.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::pdfium::{self, Document, PdfError};

pub(crate) const HOST_ARG: &str = "--pdf-host";
const MAX_PDF_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub(crate) enum Request {
    Open {
        id: u64,
        path: String,
        #[serde(default)]
        password: Option<String>,
    },
    Close {
        id: u64,
        doc: u64,
    },
    PageSize {
        id: u64,
        doc: u64,
        page: u32,
    },
    Render {
        id: u64,
        doc: u64,
        page: u32,
        /// Box the whole page is laid out in, device pixels.
        width: u32,
        height: u32,
        /// Render only this `[x, y, w, h]` window inside that box; the frame is the window.
        #[serde(default)]
        window: Option<[u32; 4]>,
        #[serde(default)]
        rotate: i32,
    },
    Text {
        id: u64,
        doc: u64,
        page: u32,
    },
    Find {
        id: u64,
        doc: u64,
        page: u32,
        query: String,
        #[serde(default)]
        match_case: bool,
        #[serde(default)]
        whole_word: bool,
        #[serde(default)]
        start: i32,
    },
    Links {
        id: u64,
        doc: u64,
        page: u32,
    },
    Outline {
        id: u64,
        doc: u64,
    },
    PageLabels {
        id: u64,
        doc: u64,
    },
    Meta {
        id: u64,
        doc: u64,
    },
    Shutdown {
        id: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Event {
    Response {
        id: u64,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    Frame {
        id: u64,
        path: String,
        width: u32,
        height: u32,
        stride: u32,
    },
}

#[derive(Serialize)]
struct OpenResult {
    doc: u64,
    pages: u32,
    permissions: u32,
    user_permissions: u32,
}

#[derive(Serialize)]
struct PageSizeResult {
    width: f32,
    height: f32,
    rotation: i32,
    media: [f32; 4],
}

#[derive(Serialize)]
struct CharDto {
    i: i32,
    u: u32,
    l: f32,
    t: f32,
    r: f32,
    b: f32,
    s: f32,
}

#[derive(Serialize)]
struct TextResult {
    text: String,
    chars: Vec<CharDto>,
    page: PageSizeResult,
}

#[derive(Serialize)]
struct FindResult {
    index: i32,
    count: i32,
}

#[derive(Serialize)]
struct LinkDto {
    rect: [f32; 4],
    quad: Option<[f32; 8]>,
    page: Option<u32>,
    uri: String,
}

struct State {
    pdfium: &'static pdfium::Pdfium,
    documents: HashMap<u64, Document>,
    next_doc: u64,
    frame_dir: PathBuf,
}

pub(crate) fn host_main() -> Result<(), String> {
    let prepared = crate::pdf_runtime::prepare()?;
    let pdfium = pdfium::Pdfium::load(&prepared.dir, "pdfium.dll")?;
    let frame_dir = std::env::temp_dir().join("arke-pdf-frames");
    std::fs::create_dir_all(&frame_dir).map_err(|e| format!("create frame dir: {e}"))?;
    let mut state = State {
        pdfium,
        documents: HashMap::new(),
        next_doc: 1,
        frame_dir,
    };

    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("read request: {e}"))?;
        if read == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let request = match serde_json::from_str::<Request>(&line) {
            Ok(request) => request,
            Err(error) => {
                let event = Event::Response {
                    id: 0,
                    ok: false,
                    result: None,
                    error: Some(format!("bad request: {error}")),
                    code: Some("protocol".into()),
                };
                write_event(&mut out, &event)?;
                continue;
            }
        };
        let shutdown = matches!(request, Request::Shutdown { .. });
        let event = handle(&mut state, request);
        write_event(&mut out, &event)?;
        if shutdown {
            break;
        }
    }
    Ok(())
}

fn write_event(out: &mut impl Write, event: &Event) -> Result<(), String> {
    let mut json = serde_json::to_string(event).map_err(|e| e.to_string())?;
    json.push('\n');
    out.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

fn handle(state: &mut State, request: Request) -> Event {
    match request {
        Request::Open { id, path, password } => {
            let result =
                (|| {
                    let meta = std::fs::metadata(&path).map_err(|e| format!("open {path}: {e}"))?;
                    if meta.len() > MAX_PDF_BYTES {
                        return Err(format!(
                            "PDF is too large to preview ({} MiB, limit {} MiB)",
                            meta.len() / (1024 * 1024),
                            MAX_PDF_BYTES / (1024 * 1024)
                        ));
                    }
                    let bytes = std::fs::read(&path).map_err(|e| format!("read {path}: {e}"))?;
                    let document = state.pdfium.open(bytes, password.as_deref()).map_err(
                        |error: PdfError| {
                            let code = match error {
                                PdfError::Password => "password",
                                PdfError::Format => "format",
                                PdfError::Security => "security",
                                PdfError::Unknown(_) => "engine",
                            };
                            format!("{code}: {}", error.message())
                        },
                    )?;
                    let doc = state.next_doc;
                    state.next_doc += 1;
                    let pages = document.page_count();
                    let (permissions, user_permissions) = document.permissions();
                    state.documents.insert(doc, document);
                    Ok(OpenResult {
                        doc,
                        pages,
                        permissions,
                        user_permissions,
                    })
                })();
            response(id, result)
        }
        Request::Close { id, doc } => {
            state.documents.remove(&doc);
            response(id, Ok(serde_json::json!({})))
        }
        Request::PageSize { id, doc, page } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            let Some(page_handle) = document.page(page) else {
                return error(id, "no such page", "page");
            };
            let size = page_handle.size();
            let media = page_handle
                .media_box()
                .map(|(left, bottom, right, top)| [left, bottom, right, top])
                .unwrap_or([0.0, 0.0, size.0, size.1]);
            response(
                id,
                Ok(PageSizeResult {
                    width: size.0,
                    height: size.1,
                    rotation: page_handle.rotation().max(0) * 90,
                    media,
                }),
            )
        }
        Request::Render {
            id,
            doc,
            page,
            width,
            height,
            window,
            rotate,
        } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            let Some(page_handle) = document.page(page) else {
                return error(id, "no such page", "page");
            };
            let render = match window {
                Some([x, y, w, h]) => {
                    page_handle.render_window((width, height), (x, y, w, h), rotate)
                }
                None => page_handle.render(width, height, rotate),
            };
            let Some(render) = render else {
                return error(id, "the page could not be rendered", "render");
            };
            let name = format!("frame-{}-{doc}-{page}-{id}.bgra", std::process::id());
            let path = state.frame_dir.join(name);
            let mut file = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => file,
                Err(err) => return error(id, &format!("create frame: {err}"), "io"),
            };
            if let Err(err) = file.write_all(&render.pixels) {
                let _ = std::fs::remove_file(&path);
                return error(id, &format!("write frame: {err}"), "io");
            }
            Event::Frame {
                id,
                path: path.to_string_lossy().into_owned(),
                width: render.width,
                height: render.height,
                stride: render.stride,
            }
        }
        Request::Text { id, doc, page } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            let Some(page_handle) = document.page(page) else {
                return error(id, "no such page", "page");
            };
            let size = page_handle.size();
            let media = page_handle
                .media_box()
                .map(|(left, bottom, right, top)| [left, bottom, right, top])
                .unwrap_or([0.0, 0.0, size.0, size.1]);
            let Some(text_page) = page_handle.text() else {
                return response(
                    id,
                    Ok(TextResult {
                        text: String::new(),
                        chars: Vec::new(),
                        page: PageSizeResult {
                            width: size.0,
                            height: size.1,
                            rotation: page_handle.rotation().max(0) * 90,
                            media,
                        },
                    }),
                );
            };
            let chars = text_page
                .chars()
                .into_iter()
                .map(|ch| CharDto {
                    i: ch.index,
                    u: ch.unicode,
                    l: ch.left,
                    t: ch.top,
                    r: ch.right,
                    b: ch.bottom,
                    s: ch.size,
                })
                .collect();
            response(
                id,
                Ok(TextResult {
                    text: text_page.text(),
                    chars,
                    page: PageSizeResult {
                        width: size.0,
                        height: size.1,
                        rotation: page_handle.rotation().max(0) * 90,
                        media,
                    },
                }),
            )
        }
        Request::Find {
            id,
            doc,
            page,
            query,
            match_case,
            whole_word,
            start,
        } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            let Some(page_handle) = document.page(page) else {
                return error(id, "no such page", "page");
            };
            let Some(text_page) = page_handle.text() else {
                return response(
                    id,
                    Ok(FindResult {
                        index: -1,
                        count: 0,
                    }),
                );
            };
            let mut flags = 0;
            if match_case {
                flags |= pdfium::FPDF_MATCHCASE;
            }
            if whole_word {
                flags |= pdfium::FPDF_MATCHWHOLEWORD;
            }
            let found = text_page.find(&query, flags, start);
            response(
                id,
                Ok(match found {
                    Some(found) => FindResult {
                        index: found.index,
                        count: found.count,
                    },
                    None => FindResult {
                        index: -1,
                        count: 0,
                    },
                }),
            )
        }
        Request::Links { id, doc, page } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            let Some(page_handle) = document.page(page) else {
                return error(id, "no such page", "page");
            };
            let links = page_handle
                .links()
                .into_iter()
                .map(|link| LinkDto {
                    rect: [
                        link.rect.left,
                        link.rect.top,
                        link.rect.right,
                        link.rect.bottom,
                    ],
                    quad: link.quad.map(|quad| {
                        [
                            quad.x1, quad.y1, quad.x2, quad.y2, quad.x3, quad.y3, quad.x4, quad.y4,
                        ]
                    }),
                    page: link.page,
                    uri: link.uri,
                })
                .collect::<Vec<_>>();
            response(id, Ok(links))
        }
        Request::Outline { id, doc } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            response(id, Ok(document.outline()))
        }
        Request::PageLabels { id, doc } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            response(id, Ok(document.page_labels()))
        }
        Request::Meta { id, doc } => {
            let Some(document) = state.documents.get(&doc) else {
                return error(id, "unknown document", "doc");
            };
            let tags = [
                "Title",
                "Author",
                "Subject",
                "Keywords",
                "Creator",
                "Producer",
                "CreationDate",
                "ModDate",
            ];
            let mut values = serde_json::Map::new();
            for tag in tags {
                values.insert(
                    tag.to_string(),
                    serde_json::Value::String(document.meta(tag)),
                );
            }
            values.insert(
                "Pages".into(),
                serde_json::Value::Number(document.page_count().into()),
            );
            let (permissions, user_permissions) = document.permissions();
            values.insert("Permissions".into(), serde_json::json!(permissions));
            values.insert(
                "UserPermissions".into(),
                serde_json::json!(user_permissions),
            );
            response(id, Ok(serde_json::Value::Object(values)))
        }
        Request::Shutdown { id } => response(id, Ok(serde_json::json!({}))),
    }
}

fn response<T: Serialize>(id: u64, result: Result<T, String>) -> Event {
    match result {
        Ok(value) => Event::Response {
            id,
            ok: true,
            result: serde_json::to_value(value).ok(),
            error: None,
            code: None,
        },
        Err(error) => Event::Response {
            id,
            ok: false,
            result: None,
            error: Some(error),
            code: Some("host".into()),
        },
    }
}

fn error(id: u64, message: &str, code: &str) -> Event {
    Event::Response {
        id,
        ok: false,
        result: None,
        error: Some(message.into()),
        code: Some(code.into()),
    }
}

#[cfg(test)]
mod tests {
    /// The child process `pdf_session` starts in tests: the test binary, filtered to this one
    /// ignored test, runs the real host protocol.
    #[test]
    #[ignore]
    fn host_child() {
        if std::env::var_os("ARKE_PDF_HOST_CHILD").is_some()
            && let Err(error) = super::host_main()
        {
            eprintln!("pdf host: {error}");
        }
    }
}
