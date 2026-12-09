//! GPUI tests for "Merge to PDF": several selected images become one PDF, a page each, in the
//! folder, named after it; the new PDF is selected and renamed like a new archive.
//!
//! The images are real files under %TEMP% (the merge reads them), while the folder listing is the
//! FakeFs one; the PDF made on disk is added to it and the watcher event sent, as the file system
//! would.

use super::*;
use lopdf::Document;

/// `%TEMP%\arke-merge-<tag>-<random>\Photos` with `images` written into it. The guard deletes the
/// folder when dropped.
fn sandbox(tag: &str, images: &[(&str, Vec<u8>)]) -> (PathBuf, tempfile::TempDir) {
    let guard = tempfile::Builder::new()
        .prefix(&format!("arke-merge-{tag}-"))
        .tempdir()
        .unwrap();
    let dir = guard.path().join("Photos");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, bytes) in images {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    (dir, guard)
}

/// A solid-color PNG.
fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba(color));
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// The folder opened in a view, listing `images` as files.
fn open<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    images: &[(&str, Vec<u8>)],
) -> (Arc<FakeFs>, Entity<Explorer>, &'a mut VisualTestContext) {
    let fs = FakeFs::new();
    let entries = images
        .iter()
        .map(|(name, bytes)| file(name, bytes.len() as u64))
        .collect();
    fs.insert_dir(dir, entries);
    let dir_str = dir.to_string_lossy().into_owned();
    let (view, cx) = setup(
        cx,
        Arc::clone(&fs),
        Arc::new(FakeShell::default()),
        &dir_str,
    );
    wait_until(cx, &view, "load", loaded(&dir_str));
    wait_watcher(&fs, dir);
    (fs, view, cx)
}

/// Selects `names`, opens their menu and returns its labels.
fn menu_for(view: &Entity<Explorer>, cx: &mut VisualTestContext, names: &[&str]) -> Vec<String> {
    let row = view
        .update(cx, |v, _| {
            v.selection
                .select_names(names.iter().map(|n| Arc::<str>::from(*n)));
            view_names(v).iter().position(|n| n == names[0])
        })
        .expect("first item is listed");
    right_click(view, cx, Some(row));
    assert_eq!(view.update(cx, |v, _| v.selection.len()), names.len());
    menu_labels(view, cx).unwrap_or_default()
}

/// Selects `names` and starts merging them from the context menu of the first one.
fn start_merge(view: &Entity<Explorer>, cx: &mut VisualTestContext, names: &[&str]) {
    let _ = menu_for(view, cx, names);
    run_command(view, cx, MenuCommand::MergePdf);
}

/// [`start_merge`], then waits until the job is over.
fn merge(view: &Entity<Explorer>, cx: &mut VisualTestContext, names: &[&str]) {
    start_merge(view, cx, names);
    wait_until(cx, view, "merged", |v| v.extract_jobs.is_empty());
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

/// The PDF shows up in the folder listing.
fn list(fs: &FakeFs, view: &Entity<Explorer>, cx: &mut VisualTestContext, dir: &Path, name: &str) {
    fs.add_file(dir, name, 100);
    fs.emit_changed(dir, &[name]);
    wait_until(cx, view, "PDF listed", |v| {
        view_names(v).iter().any(|n| n == name)
    });
    frames(cx);
}

fn selected(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |v, _| {
        let mut names: Vec<String> = v.selection.names().map(ToString::to_string).collect();
        names.sort();
        names
    })
}

fn renaming(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Option<String> {
    view.update(cx, |v, _| v.renaming.as_ref().map(|r| r.name.to_string()))
}

#[gpui::test]
fn several_images_offer_a_merge(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("b.jpg", png(3, 4, [0, 0, 255, 255])),
    ];
    let (dir, _guard) = sandbox("offer", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    let labels = menu_for(&view, cx, &["a.png", "b.jpg"]);
    assert!(
        labels.iter().any(|label| label.contains("Photos.pdf")),
        "{labels:?}"
    );
}

#[gpui::test]
fn a_single_image_is_not_offered_a_pdf(cx: &mut TestAppContext) {
    let images = [("a.png", png(4, 3, [255, 0, 0, 255]))];
    let (dir, _guard) = sandbox("single", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    let labels = menu_for(&view, cx, &["a.png"]);
    assert!(
        !labels.iter().any(|label| label.contains("Photos.pdf")),
        "{labels:?}"
    );
}

#[gpui::test]
fn a_mixed_selection_is_not_offered_a_pdf(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("notes.txt", b"notes".to_vec()),
    ];
    let (dir, _guard) = sandbox("mixed", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    let labels = menu_for(&view, cx, &["a.png", "notes.txt"]);
    assert!(
        !labels.iter().any(|label| label.contains("Photos.pdf")),
        "{labels:?}"
    );
}

#[gpui::test]
fn merging_images_makes_one_pdf_with_a_page_each(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("b.png", png(3, 4, [0, 0, 255, 255])),
    ];
    let (dir, _guard) = sandbox("pages", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    merge(&view, cx, &["a.png", "b.png"]);
    assert_eq!(view.update(cx, |v, _| v.error.clone()), None);
    assert!(!dir.join("Photos.pdf.partial").exists());
    let doc = Document::load_mem(&std::fs::read(dir.join("Photos.pdf")).unwrap()).unwrap();
    assert_eq!(doc.get_pages().len(), 2);
    // The first listed image is landscape, the second portrait: each page follows its image.
    let pages = doc.get_pages();
    let box_of = |page: u32| {
        let id = *pages.get(&page).unwrap();
        let array = doc
            .get_dictionary(id)
            .unwrap()
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap()
            .clone();
        (array[2].as_float().unwrap(), array[3].as_float().unwrap())
    };
    let (w, h) = box_of(1);
    assert!(w > h, "{w}×{h}");
    let (w, h) = box_of(2);
    assert!(h > w, "{w}×{h}");
}

#[gpui::test]
fn the_new_pdf_is_selected_and_renamed(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("b.png", png(3, 4, [0, 0, 255, 255])),
    ];
    let (dir, _guard) = sandbox("rename", &images);
    let (fs, view, cx) = open(cx, &dir, &images);
    merge(&view, cx, &["a.png", "b.png"]);
    assert_eq!(renaming(&view, cx), None);
    list(&fs, &view, cx, &dir, "Photos.pdf");
    assert_eq!(renaming(&view, cx).as_deref(), Some("Photos.pdf"));
    assert_eq!(selected(&view, cx), ["Photos.pdf"]);
}

#[gpui::test]
fn a_taken_pdf_name_is_numbered(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("b.png", png(3, 4, [0, 0, 255, 255])),
        ("Photos.pdf", b"old".to_vec()),
    ];
    let (dir, _guard) = sandbox("taken", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    merge(&view, cx, &["a.png", "b.png"]);
    assert!(dir.join("Photos (2).pdf").is_file());
    assert_eq!(std::fs::read(dir.join("Photos.pdf")).unwrap(), b"old");
    assert_eq!(selected(&view, cx), ["Photos (2).pdf"]);
}

#[gpui::test]
fn an_unreadable_image_is_skipped(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("broken.png", b"not a picture".to_vec()),
    ];
    let (dir, _guard) = sandbox("skipped", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    merge(&view, cx, &["a.png", "broken.png"]);
    assert_eq!(view.update(cx, |v, _| v.error.clone()), None);
    let doc = Document::load_mem(&std::fs::read(dir.join("Photos.pdf")).unwrap()).unwrap();
    assert_eq!(doc.get_pages().len(), 1);
    let notice = view.update(cx, |v, _| v.notice.clone()).unwrap_or_default();
    assert!(notice.contains('1'), "{notice}");
}

#[gpui::test]
fn nothing_readable_is_an_error_without_a_file(cx: &mut TestAppContext) {
    let images = [
        ("one.png", b"not a picture".to_vec()),
        ("two.png", b"also not a picture".to_vec()),
    ];
    let (dir, _guard) = sandbox("nothing", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    merge(&view, cx, &["one.png", "two.png"]);
    assert!(view.update(cx, |v, _| v.error.is_some()));
    assert!(!dir.join("Photos.pdf").exists());
    assert!(!dir.join("Photos.pdf.partial").exists());
}
