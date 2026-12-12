//! GPUI tests for "Convert format": images selected in the context menu are written as new
//! files in another format beside their sources; the original is kept and a batch converts one
//! by one, skipping sources already in the target format.
//!
//! The images are real files under %TEMP% (the conversion reads them), while the folder listing
//! is the FakeFs one.

use super::*;
use arke_core::image_convert::ConvertFormat;

/// `%TEMP%\arke-convert-<tag>-<random>\Pictures` with `images` written into it. The guard deletes
/// the folder when dropped.
fn sandbox(tag: &str, images: &[(&str, Vec<u8>)]) -> (PathBuf, tempfile::TempDir) {
    let guard = tempfile::Builder::new()
        .prefix(&format!("arke-convert-{tag}-"))
        .tempdir()
        .unwrap();
    let dir = guard.path().join("Pictures");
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

/// A solid-color JPEG.
fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(width, height, image::Rgb([30, 90, 200]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out)
        .encode_image(&image)
        .unwrap();
    out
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

/// The target rows of the open "Convert format" submenu, if the menu has it.
fn convert_submenu(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    let label = t!("menu.convert_image").into_owned();
    view.update(cx, |v, _| {
        v.context_menu
            .as_ref()
            .and_then(|m| m.own_submenu_for_test(&label))
    })
}

/// Selects `names` and converts them to `format` from the context menu of the first one.
fn run_convert(
    view: &Entity<Explorer>,
    cx: &mut VisualTestContext,
    names: &[&str],
    format: ConvertFormat,
) {
    let _ = menu_for(view, cx, names);
    run_command(view, cx, MenuCommand::ConvertImage(format));
}

/// [`run_convert`], then waits until the job is over.
fn convert(
    view: &Entity<Explorer>,
    cx: &mut VisualTestContext,
    names: &[&str],
    format: ConvertFormat,
) {
    run_convert(view, cx, names, format);
    wait_until(cx, view, "converted", |v| v.extract_jobs.is_empty());
}

fn selected(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |v, _| {
        let mut names: Vec<String> = v.selection.names().map(ToString::to_string).collect();
        names.sort();
        names
    })
}

/// Every file name in `dir`.
fn disk_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[gpui::test]
fn a_single_png_offers_every_other_format(cx: &mut TestAppContext) {
    let images = [("a.png", png(4, 3, [255, 0, 0, 255]))];
    let (dir, _guard) = sandbox("offer", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    let labels = menu_for(&view, cx, &["a.png"]);
    let entry = format!("{} ›", t!("menu.convert_image"));
    assert!(labels.contains(&entry), "{labels:?}");
    let targets = convert_submenu(&view, cx).expect("a conversion submenu");
    assert_eq!(
        targets,
        [
            t!("menu.convert_jpeg").into_owned(),
            t!("menu.convert_webp").into_owned(),
            t!("menu.convert_bmp").into_owned(),
            t!("menu.convert_tiff").into_owned(),
            t!("menu.convert_ico").into_owned(),
        ],
        "PNG is the source's own format"
    );
}

#[gpui::test]
fn a_png_converts_to_an_icon(cx: &mut TestAppContext) {
    let images = [("a.png", png(8, 4, [10, 120, 220, 255]))];
    let (dir, _guard) = sandbox("ico", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    convert(&view, cx, &["a.png"], ConvertFormat::Ico);
    assert_eq!(view.update(cx, |v, _| v.error.clone()), None);
    let made = dir.join("a.ico");
    assert!(made.is_file());
    let image = image::open(&made).unwrap();
    assert_eq!(
        (image.width(), image.height()),
        (8, 8),
        "a transparent square"
    );
    assert!(!dir.join("a.ico.partial").exists());
    assert_eq!(selected(&view, cx), ["a.ico"]);
}

#[gpui::test]
fn a_jpeg_is_not_offered_jpeg(cx: &mut TestAppContext) {
    let images = [("b.jpg", jpeg(4, 3))];
    let (dir, _guard) = sandbox("jpeg", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    let _ = menu_for(&view, cx, &["b.jpg"]);
    let targets = convert_submenu(&view, cx).expect("a conversion submenu");
    assert!(
        !targets.contains(&t!("menu.convert_jpeg").into_owned()),
        "{targets:?}"
    );
    assert!(targets.contains(&t!("menu.convert_png").into_owned()));
}

#[gpui::test]
fn a_mixed_selection_is_not_offered_conversion(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("notes.txt", b"notes".to_vec()),
    ];
    let (dir, _guard) = sandbox("mixed", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    let labels = menu_for(&view, cx, &["a.png", "notes.txt"]);
    let entry = format!("{} ›", t!("menu.convert_image"));
    assert!(!labels.contains(&entry), "{labels:?}");
    assert_eq!(convert_submenu(&view, cx), None);
}

#[gpui::test]
fn a_single_image_converts_to_a_new_file(cx: &mut TestAppContext) {
    let source = png(9, 5, [10, 120, 220, 255]);
    let images = [("a.png", source.clone())];
    let (dir, _guard) = sandbox("single", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    convert(&view, cx, &["a.png"], ConvertFormat::Jpeg);
    assert_eq!(view.update(cx, |v, _| v.error.clone()), None);
    assert_eq!(
        std::fs::read(dir.join("a.png")).unwrap(),
        source,
        "source kept"
    );
    let made = dir.join("a.jpg");
    assert!(made.is_file());
    let image = image::open(&made).unwrap();
    assert_eq!((image.width(), image.height()), (9, 5));
    assert!(!dir.join("a.jpg.partial").exists());
    assert_eq!(selected(&view, cx), ["a.jpg"], "the new file is selected");
}

#[gpui::test]
fn several_images_convert_one_by_one(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("b.png", png(3, 4, [0, 0, 255, 255])),
    ];
    let (dir, _guard) = sandbox("batch", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    convert(&view, cx, &["a.png", "b.png"], ConvertFormat::Jpeg);
    assert_eq!(view.update(cx, |v, _| v.error.clone()), None);
    assert!(dir.join("a.jpg").is_file());
    assert!(dir.join("b.jpg").is_file());
    assert!(dir.join("a.png").is_file() && dir.join("b.png").is_file());
}

#[gpui::test]
fn images_already_in_the_target_format_are_skipped(cx: &mut TestAppContext) {
    let untouched = jpeg(6, 6);
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("b.jpg", untouched.clone()),
    ];
    let (dir, _guard) = sandbox("skip", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    convert(&view, cx, &["a.png", "b.jpg"], ConvertFormat::Jpeg);
    assert_eq!(view.update(cx, |v, _| v.error.clone()), None);
    assert!(dir.join("a.jpg").is_file());
    assert_eq!(std::fs::read(dir.join("b.jpg")).unwrap(), untouched);
    let notice = view.update(cx, |v, _| v.notice.clone()).unwrap_or_default();
    assert!(
        notice.contains(&t!("convert.skipped", count = 1).into_owned()),
        "{notice}"
    );
}

#[gpui::test]
fn a_taken_name_is_numbered(cx: &mut TestAppContext) {
    let images = [
        ("a.png", png(4, 3, [255, 0, 0, 255])),
        ("a.jpg", b"old".to_vec()),
    ];
    let (dir, _guard) = sandbox("taken", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    convert(&view, cx, &["a.png"], ConvertFormat::Jpeg);
    assert!(dir.join("a (2).jpg").is_file(), "{:?}", disk_names(&dir));
    assert_eq!(std::fs::read(dir.join("a.jpg")).unwrap(), b"old");
    assert_eq!(selected(&view, cx), ["a (2).jpg"]);
}

#[gpui::test]
fn a_broken_image_is_an_error_without_files(cx: &mut TestAppContext) {
    let images = [("broken.png", b"not a picture".to_vec())];
    let (dir, _guard) = sandbox("broken", &images);
    let (_fs, view, cx) = open(cx, &dir, &images);
    convert(&view, cx, &["broken.png"], ConvertFormat::Jpeg);
    let error = view.update(cx, |v, _| v.error.clone()).unwrap_or_default();
    assert!(error.contains("broken.png"), "{error}");
    assert!(!dir.join("broken.jpg").exists());
    assert!(!dir.join("broken.jpg.partial").exists());
    assert_eq!(disk_names(&dir), ["broken.png"]);
}
