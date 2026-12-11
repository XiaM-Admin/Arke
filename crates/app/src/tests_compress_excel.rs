//! GPUI tests for "Compress Excel": the context menu offers the run for exactly one workbook, the
//! options panel opens on the balanced level and hands its choice back to the pane, and the
//! background job rewrites the file in place, keeping the original as a `.bak`.
//!
//! The engine reads and writes a real disk, so the folder is a real one under %TEMP% and the
//! workbook in it is a real file; only the listing is the FakeFs one, as in `tests_compress.rs`
//! and `tests_merge_pdf.rs`. Results the engine reaches only on unusual workbooks (a rewrite that
//! would not be smaller, a cancelled run, an unreadable one) are injected, as `tests_compress.rs`
//! does for its own outcomes.

use arke_core::excel_compress::{
    ExcelCompressError, ExcelCompressStats, ExcelCompressSummary, ExcelImageOptions, ExcelTrim,
};

use crate::compress_excel::{CompressExcelDialog, ExcelChoice, ExcelTier};

use super::*;

/// The workbook the folder holds in every test.
const WORKBOOK: &str = "report.xlsx";

/// `%TEMP%\arke-excel-<tag>-<random>`, with the workbook written into it. The guard deletes the
/// folder when dropped.
fn sandbox(tag: &str, bytes: &[u8]) -> (PathBuf, tempfile::TempDir) {
    let guard = tempfile::Builder::new()
        .prefix(&format!("arke-excel-{tag}-"))
        .tempdir()
        .unwrap();
    let dir = guard.path().to_path_buf();
    std::fs::write(dir.join(WORKBOOK), bytes).unwrap();
    (dir, guard)
}

/// A workbook whose parts are stored, not deflated: the rewrite deflates the package, so it always
/// comes out smaller, whatever zlib makes of the input. The trailing empty row and the string
/// nothing refers to give the rewrites something to drop as well.
fn book() -> Vec<u8> {
    const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
    const SHEET_TYPE: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

    let types = format!(
        r#"<?xml version="1.0"?><Types xmlns="{CT}">\
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>\
<Default Extension="xml" ContentType="application/xml"/>\
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>\
<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>\
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>\
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{SHEET_TYPE}"/>\
</Types>"#
    );
    let root = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
    );
    let workbook = format!(
        r#"<?xml version="1.0"?><workbook xmlns="{S}" xmlns:r="{REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let workbook_rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="{PKG}">\
<Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/>\
<Relationship Id="rId2" Type="{REL}/sharedStrings" Target="sharedStrings.xml"/>\
<Relationship Id="rId3" Type="{REL}/styles" Target="styles.xml"/>\
</Relationships>"#
    );
    let strings = format!(
        r#"<?xml version="1.0"?><sst xmlns="{S}">\
<si><t>Name</t></si><si><t>Total</t></si><si><t>0042</t></si><si><t>unused</t></si>\
</sst>"#
    );
    let styles = format!(r#"<?xml version="1.0"?><styleSheet xmlns="{S}"/>"#);
    // Row 9 holds nothing but a space, so the tail trim has a row to drop.
    let sheet = format!(
        r#"<?xml version="1.0"?><worksheet xmlns="{S}"><dimension ref="A1:B9"/><sheetData>\
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>\
<row r="2"><c r="A2"><v>12.5</v></c><c r="B2" t="s"><v>2</v></c></row>\
<row r="9"><c r="B9" t="inlineStr"><is><t> </t></is></c></row>\
</sheetData></worksheet>"#
    );

    stored(&[
        ("_rels/.rels", root),
        ("[Content_Types].xml", types),
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", workbook_rels),
        ("xl/sharedStrings.xml", strings),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", sheet),
    ])
}

/// A zip with these parts stored (not deflated).
fn stored(parts: &[(&str, String)]) -> Vec<u8> {
    use std::io::Write as _;

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let settings =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in parts {
        zip.start_file(*name, settings).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The workbook and `extra`, listed in the folder, which is opened in a view.
fn open<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    extra: Vec<Entry>,
) -> (Arc<FakeFs>, Entity<Explorer>, &'a mut VisualTestContext) {
    let fs = FakeFs::new();
    let mut entries = vec![file(
        WORKBOOK,
        std::fs::metadata(dir.join(WORKBOOK)).map_or(1, |meta| meta.len()),
    )];
    entries.extend(extra);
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

/// [`open`], in a whole window: the options panel belongs to the workspace.
fn open_workspace<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    extra: Vec<Entry>,
) -> (
    Arc<FakeFs>,
    Entity<Workspace>,
    Entity<Explorer>,
    &'a mut VisualTestContext,
) {
    let fs = FakeFs::new();
    let mut entries = vec![file(
        WORKBOOK,
        std::fs::metadata(dir.join(WORKBOOK)).map_or(1, |meta| meta.len()),
    )];
    entries.extend(extra);
    fs.insert_dir(dir, entries);
    let dir_str = dir.to_string_lossy().into_owned();
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), &dir_str);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(&dir_str));
    wait_watcher(&fs, dir);
    (fs, ws, view, cx)
}

/// The label the menu gives the run.
fn label() -> String {
    t!("menu.compress_excel").into_owned()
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

/// A few frames, so anything that waits for a listing has had its turn.
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

/// The names in `dir`, sorted: what the run left behind, `.bak` and `.partial` included.
fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The panel the workspace has open, if any.
fn panel(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<CompressExcelDialog>> {
    ws.update(cx, |ws, _| ws.compress_excel_for_test())
}

/// Right-clicks the workbook and runs the command from its menu: the workspace opens the panel.
fn open_panel(
    ws: &Entity<Workspace>,
    view: &Entity<Explorer>,
    cx: &mut VisualTestContext,
) -> Entity<CompressExcelDialog> {
    right_click(view, cx, Some(0));
    run_command(view, cx, MenuCommand::CompressExcel);
    frames(cx);
    panel(ws, cx).expect("the options panel opens")
}

/// The options the panel would send.
fn chosen(panel: &Entity<CompressExcelDialog>, cx: &mut VisualTestContext) -> ExcelChoice {
    panel.read_with(cx, |dialog, _| dialog.choice_for_test())
}

/// The level the panel shows; `None` is "Custom".
fn tier(panel: &Entity<CompressExcelDialog>, cx: &mut VisualTestContext) -> Option<ExcelTier> {
    panel.read_with(cx, |dialog, _| dialog.tier_for_test())
}

/// What the explorer says about the file itself: the last message, or the error.
fn notice(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> String {
    view.update(cx, |v, _| v.notice.clone()).unwrap_or_default()
}

fn error(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Option<String> {
    view.update(cx, |v, _| v.error.clone())
}

/// A summary the engine returns without touching a file.
fn summary(before: u64, kept_original: bool, cancelled: bool) -> ExcelCompressSummary {
    ExcelCompressSummary {
        stats: ExcelCompressStats::default(),
        before,
        after: before,
        backup: None,
        kept_original,
        cancelled,
    }
}

/// The balanced level's own values, for the runs no panel drives.
fn balanced() -> ExcelChoice {
    ExcelChoice {
        trim: ExcelTrim::TailOnly,
        optimize_types: true,
        keep_hidden: true,
        image: Some(ExcelImageOptions {
            max_width: 800,
            jpeg_quality: 85,
            png_to_jpeg: false,
        }),
    }
}

// ───────────────────────── The menu ─────────────────────────

#[gpui::test]
fn a_single_workbook_offers_the_run(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("offer", &book());
    let (_fs, view, cx) = open(cx, &dir, Vec::new());
    let labels = menu_for(&view, cx, &[WORKBOOK]);
    assert!(labels.contains(&label()), "{labels:?}");
}

/// One item, and a workbook: anything else has no run of its own.
#[gpui::test]
fn only_a_single_workbook_offers_the_run(cx: &mut TestAppContext) {
    let (folder, _guard) = sandbox("only", &book());
    let (_fs, view, cx) = open(
        cx,
        &folder,
        vec![
            file("old.xls", 4),
            file("table.csv", 4),
            file("notes.txt", 4),
            file("UPPER.XLSX", 4),
            dir("docs"),
        ],
    );
    let offers = |cx: &mut VisualTestContext, names: &[&str]| {
        let labels = menu_for(&view, cx, names);
        cx.simulate_keystrokes("escape");
        labels.contains(&label())
    };

    assert!(offers(cx, &[WORKBOOK]), "a workbook is offered the run");
    assert!(offers(cx, &["UPPER.XLSX"]), "the .xlsx check ignores case");
    assert!(!offers(cx, &["old.xls"]), "an .xls is not a workbook");
    assert!(!offers(cx, &["table.csv"]), "nor is a .csv");
    assert!(!offers(cx, &["notes.txt"]), "nor is any other file");
    assert!(
        !offers(cx, &["docs"]),
        "a folder is compressed as an archive"
    );
    assert!(
        !offers(cx, &[WORKBOOK, "notes.txt"]),
        "several items are compressed as one archive"
    );
}

// ───────────────────────── The options panel ─────────────────────────

#[gpui::test]
fn the_panel_opens_on_the_balanced_level(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("panel", &book());
    let (_fs, ws, view, cx) = open_workspace(cx, &dir, Vec::new());
    let panel = open_panel(&ws, &view, cx);

    assert_eq!(tier(&panel, cx), Some(ExcelTier::Balanced));
    let options = chosen(&panel, cx);
    assert_eq!(options.trim, ExcelTrim::TailOnly);
    assert!(options.optimize_types, "the balanced level optimises types");
    assert!(options.keep_hidden, "hidden sheets are kept by default");
    assert_eq!(
        options.image,
        Some(ExcelImageOptions {
            max_width: 800,
            jpeg_quality: 85,
            png_to_jpeg: false,
        })
    );
}

#[gpui::test]
fn a_level_switch_rewrites_the_options(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("levels", &book());
    let (_fs, ws, view, cx) = open_workspace(cx, &dir, Vec::new());
    let panel = open_panel(&ws, &view, cx);

    // Lossless: trimming the tail only, and the pictures are left alone.
    panel.update(cx, |dialog, cx| {
        dialog.set_tier_for_test(ExcelTier::Lossless, cx);
    });
    assert_eq!(tier(&panel, cx), Some(ExcelTier::Lossless));
    let options = chosen(&panel, cx);
    assert_eq!(options.trim, ExcelTrim::TailOnly);
    assert!(!options.optimize_types, "lossless touches no cell");
    assert_eq!(options.image, None, "lossless leaves the pictures alone");

    // Extreme: every empty row and column, and the pictures recompressed harder.
    panel.update(cx, |dialog, cx| {
        dialog.set_tier_for_test(ExcelTier::Extreme, cx);
    });
    assert_eq!(tier(&panel, cx), Some(ExcelTier::Extreme));
    let options = chosen(&panel, cx);
    assert_eq!(options.trim, ExcelTrim::AllEmpty);
    assert!(options.optimize_types);
    assert_eq!(
        options.image,
        Some(ExcelImageOptions {
            max_width: 640,
            jpeg_quality: 72,
            png_to_jpeg: true,
        })
    );

    // Balanced again: its own picture values come back.
    panel.update(cx, |dialog, cx| {
        dialog.set_tier_for_test(ExcelTier::Balanced, cx);
    });
    assert_eq!(
        chosen(&panel, cx).image,
        Some(ExcelImageOptions {
            max_width: 800,
            jpeg_quality: 85,
            png_to_jpeg: false,
        })
    );
}

/// A parameter set by hand keeps its value and makes the level "Custom"; a level click replaces
/// what was set by hand.
#[gpui::test]
fn a_hand_changed_parameter_makes_the_level_custom(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("custom", &book());
    let (_fs, ws, view, cx) = open_workspace(cx, &dir, Vec::new());
    let panel = open_panel(&ws, &view, cx);

    panel.update(cx, |dialog, cx| dialog.set_width_for_test(1200, cx));
    assert_eq!(tier(&panel, cx), None, "a width set by hand reads Custom");
    let options = chosen(&panel, cx);
    assert_eq!(
        options.image.map(|image| image.max_width),
        Some(1200),
        "the width stays what was picked"
    );
    assert!(
        options.image.is_some(),
        "the pictures are still recompressed"
    );
    assert_eq!(options.trim, ExcelTrim::TailOnly, "the rest is the level's");

    panel.update(cx, |dialog, cx| dialog.set_quality_for_test(92, cx));
    panel.update(cx, CompressExcelDialog::toggle_png_for_test);
    assert_eq!(tier(&panel, cx), None);
    let options = chosen(&panel, cx);
    assert_eq!(options.image.map(|image| image.jpeg_quality), Some(92));
    assert_eq!(options.image.map(|image| image.png_to_jpeg), Some(true));

    panel.update(cx, |dialog, cx| {
        dialog.set_tier_for_test(ExcelTier::Extreme, cx);
    });
    assert_eq!(tier(&panel, cx), Some(ExcelTier::Extreme));
    assert_eq!(
        chosen(&panel, cx).image.map(|image| image.max_width),
        Some(640)
    );
}

/// Keeping hidden sheets is a safety switch of its own: it turns over without making the level
/// custom, and starts on.
#[gpui::test]
fn hidden_sheets_are_kept_unless_turned_off(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("hidden", &book());
    let (_fs, ws, view, cx) = open_workspace(cx, &dir, Vec::new());
    let panel = open_panel(&ws, &view, cx);
    assert!(chosen(&panel, cx).keep_hidden);

    panel.update(cx, CompressExcelDialog::toggle_keep_hidden_for_test);
    assert!(!chosen(&panel, cx).keep_hidden, "hidden sheets are dropped");
    assert_eq!(
        tier(&panel, cx),
        Some(ExcelTier::Balanced),
        "the switch is not a level parameter"
    );

    panel.update(cx, CompressExcelDialog::toggle_keep_hidden_for_test);
    assert!(chosen(&panel, cx).keep_hidden, "back on");
}

/// Esc, the cancel button and a press on the veil all close it without touching the folder.
#[gpui::test]
fn closing_the_panel_changes_nothing(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("close", &book());
    let before = std::fs::read(dir.join(WORKBOOK)).unwrap();
    let (_fs, ws, view, cx) = open_workspace(cx, &dir, Vec::new());

    open_panel(&ws, &view, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(panel(&ws, cx).is_none(), "Esc closes the panel");

    open_panel(&ws, &view, cx);
    let cancel = cx
        .debug_bounds("compress-excel-cancel")
        .expect("the cancel button is drawn");
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(panel(&ws, cx).is_none(), "Cancel closes the panel");

    open_panel(&ws, &view, cx);
    cx.simulate_click(
        gpui::point(gpui::px(3.), gpui::px(3.)),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(panel(&ws, cx).is_none(), "a press on the veil closes it");

    assert!(
        view.update(cx, |v, _| v.extract_jobs.is_empty()),
        "nothing was queued"
    );
    assert_eq!(
        std::fs::read(dir.join(WORKBOOK)).unwrap(),
        before,
        "the file did not move"
    );
    assert_eq!(
        files(&dir),
        vec![WORKBOOK.to_owned()],
        "no .bak, no .partial"
    );
}

// ───────────────────────── The run ─────────────────────────

/// The whole path: the menu opens the panel, the submit hands the choice to the pane, and the
/// background job replaces the file in place, the original kept as its `.bak`.
#[gpui::test]
fn a_submit_compresses_the_file_and_keeps_the_original(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("run", &book());
    let path = dir.join(WORKBOOK);
    let before = std::fs::read(&path).unwrap();
    let (fs, ws, view, cx) = open_workspace(cx, &dir, Vec::new());
    let listings = fs.read_dir_calls();

    let dialog = open_panel(&ws, &view, cx);
    dialog.update(cx, CompressExcelDialog::submit_for_test);
    cx.run_until_parked();
    assert!(panel(&ws, cx).is_none(), "the panel closes with the choice");
    wait_until(cx, &view, "compressed", |v| v.extract_jobs.is_empty());

    let after = std::fs::read(&path).unwrap();
    assert_ne!(after, before, "the file was replaced");
    assert!(
        after.len() < before.len(),
        "{} -> {}",
        before.len(),
        after.len()
    );
    assert!(
        zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).is_ok(),
        "the result is still a package"
    );
    let backup = dir.join(format!("{WORKBOOK}.bak"));
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        before,
        "the backup holds the original"
    );
    assert_eq!(
        files(&dir),
        vec![WORKBOOK.to_owned(), format!("{WORKBOOK}.bak")],
        "nothing else was left behind"
    );
    assert_eq!(error(&view, cx), None);

    // "Compressed “report.xlsx”: 1.8 KB → 700 B (62.0% smaller)": the summary names both sizes
    // and the saving (R11).
    let saved = (before.len() - after.len()) as f64 / before.len() as f64 * 100.0;
    assert_eq!(
        notice(&view, cx),
        t!(
            "excel.done",
            name = WORKBOOK,
            before = arke_core::format::format_size(before.len() as u64),
            after = arke_core::format::format_size(after.len() as u64),
            percent = format!("{saved:.1}")
        )
        .into_owned()
    );

    // The progress center has the run, done.
    let jobs = finished_jobs(cx);
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert!(jobs[0].0.contains(&*t!("op.compress_excel")), "{jobs:?}");
    assert!(jobs[0].1, "the entry is finished: {jobs:?}");

    // The folder was listed again, so the new size shows (R11).
    wait_until(cx, &view, "the folder is listed again", |_| {
        fs.read_dir_calls() > listings
    });
}

/// A rewrite that would not be smaller leaves the file as it was: the engine says so, and the app
/// passes the word on.
#[gpui::test]
fn a_workbook_that_would_not_shrink_keeps_the_original(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("kept", &book());
    let before = std::fs::read(dir.join(WORKBOOK)).unwrap();
    let (_fs, _ws, view, cx) = open_workspace(cx, &dir, Vec::new());

    view.update(cx, |v, cx| {
        v.compress_excel_done_for_test(Ok(summary(before.len() as u64, true, false)), WORKBOOK, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        view.update(cx, |v, _| v.notice.clone()),
        Some(t!("excel.kept_original", name = WORKBOOK).into_owned())
    );
    assert_eq!(error(&view, cx), None);
    assert_eq!(std::fs::read(dir.join(WORKBOOK)).unwrap(), before);
    assert_eq!(
        files(&dir),
        vec![WORKBOOK.to_owned()],
        "a kept file gets no .bak"
    );
}

#[gpui::test]
fn a_cancelled_run_changes_nothing(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("cancelled", &book());
    let before = std::fs::read(dir.join(WORKBOOK)).unwrap();
    let (_fs, _ws, view, cx) = open_workspace(cx, &dir, Vec::new());

    view.update(cx, |v, cx| {
        v.compress_excel_done_for_test(Ok(summary(before.len() as u64, false, true)), WORKBOOK, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        view.update(cx, |v, _| v.notice.clone()),
        Some(t!("excel.cancelled").into_owned())
    );
    assert_eq!(std::fs::read(dir.join(WORKBOOK)).unwrap(), before);
    assert_eq!(
        files(&dir),
        vec![WORKBOOK.to_owned()],
        "no .bak, no .partial"
    );
}

#[gpui::test]
fn an_unreadable_workbook_is_an_error(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("failed", &book());
    let before = std::fs::read(dir.join(WORKBOOK)).unwrap();
    let (_fs, _ws, view, cx) = open_workspace(cx, &dir, Vec::new());

    view.update(cx, |v, cx| {
        v.compress_excel_done_for_test(Err(ExcelCompressError::NotZip), WORKBOOK, cx);
    });
    cx.run_until_parked();

    let message = error(&view, cx).expect("the failure is reported");
    assert!(message.contains(WORKBOOK), "{message}");
    assert_eq!(std::fs::read(dir.join(WORKBOOK)).unwrap(), before);
    assert_eq!(
        files(&dir),
        vec![WORKBOOK.to_owned()],
        "no .bak, no .partial"
    );
}

/// A second run of the workbook already in flight is refused, before it reaches the queue.
#[gpui::test]
fn a_second_run_of_the_same_workbook_is_refused(cx: &mut TestAppContext) {
    let (dir, _guard) = sandbox("busy", &book());
    let path = dir.join(WORKBOOK);
    let before = std::fs::read(&path).unwrap();
    let (_fs, _ws, view, cx) = open_workspace(cx, &dir, Vec::new());

    view.update(cx, |v, cx| {
        v.start_compress_excel(path.clone(), balanced(), cx);
    });
    // The first run is still in this tab's line: the second press only says so.
    view.update(cx, |v, cx| {
        v.start_compress_excel(path.clone(), balanced(), cx);
    });
    assert_eq!(
        view.update(cx, |v, _| v.notice.clone()),
        Some(t!("excel.busy", name = WORKBOOK).into_owned())
    );

    wait_until(cx, &view, "compressed", |v| v.extract_jobs.is_empty());
    assert_eq!(finished_jobs(cx).len(), 1, "one run only");
    assert!(std::fs::read(&path).unwrap().len() < before.len());
    assert_eq!(
        files(&dir),
        vec![WORKBOOK.to_owned(), format!("{WORKBOOK}.bak")],
        "one backup, from the run that went through"
    );
}
