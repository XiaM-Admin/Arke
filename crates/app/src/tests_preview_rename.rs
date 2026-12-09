//! GPUI tests for renaming from the side preview's title: a click on the name turns it into the
//! same box a row gets, drawn in the pane, and Enter/or a click elsewhere commits as F2 does.

use super::*;
use crate::explorer::PreviewBody;
use gpui::{Modifiers, px};

fn previewed(v: &Explorer) -> bool {
    v.preview
        .as_ref()
        .is_some_and(|p| !matches!(p.body, PreviewBody::Loading(_)))
}

/// The side preview open on `dir`, the first item selected and its preview in.
fn open_preview<'a>(
    cx: &'a mut TestAppContext,
    fs: &Arc<FakeFs>,
    shell: &Arc<FakeShell>,
    dir: &'a str,
) -> (Entity<Explorer>, &'a mut VisualTestContext) {
    let (view, cx) = setup(cx, Arc::clone(fs), Arc::clone(shell), dir);
    wait_until(cx, &view, "load", loaded(dir));
    wait_watcher(fs, Path::new(dir));
    cx.simulate_resize(gpui::size(px(1200.), px(900.)));
    crate::prefs::set_preview_width(Some(px(320.)));
    view.update(cx, |v, cx| {
        v.preview_pane = true;
        cx.notify();
    });
    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "previewed", previewed);
    cx.run_until_parked();
    (view, cx)
}

/// Clicking the name in the pane opens the box there (not in the row), and Enter renames.
#[gpui::test]
fn clicking_the_pane_name_renames_in_place(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("report.docx", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (view, cx) = open_preview(cx, &fs, &shell, r"C:\p");

    let name = cx
        .debug_bounds("pane-name")
        .expect("the pane shows its name");
    cx.simulate_click(name.center(), Modifiers::none());
    cx.run_until_parked();

    view.update(cx, |v, _| {
        let renaming = v.renaming.as_ref().expect("renaming from the pane");
        assert!(renaming.pane);
        assert_eq!(&*renaming.name, "report.docx");
    });
    assert!(
        cx.debug_bounds("pane-rename-box").is_some(),
        "the box is in the title"
    );
    assert!(
        cx.debug_bounds("rename-box").is_none(),
        "the row must not draw a second box"
    );

    // Only the stem is selected: typing replaces it and keeps ".docx".
    cx.simulate_input("summary");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "renamed", |v| {
        names(v).contains(&"summary.docx".to_string())
    });
    assert_eq!(
        shell.ops(),
        [FileOp::Rename {
            path: PathBuf::from(r"C:\p\report.docx"),
            new_name: "summary.docx".into(),
        }]
    );
    view.update(cx, |v, _| assert!(v.renaming.is_none()));
    assert!(cx.debug_bounds("pane-rename-box").is_none());
    wait_until(cx, &view, "the pane shows the new name", |v| {
        v.preview
            .as_ref()
            .is_some_and(|p| p.entry.name.to_string() == "summary.docx")
    });
    cx.run_until_parked();
}

/// A name the box refuses keeps it open with the reason under it; Esc restores the plain name.
#[gpui::test]
fn a_bad_name_stays_in_the_pane_box(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("report.docx", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (view, cx) = open_preview(cx, &fs, &shell, r"C:\p");

    let name = cx.debug_bounds("pane-name").expect("the name is drawn");
    cx.simulate_click(name.center(), Modifiers::none());
    cx.run_until_parked();

    cx.simulate_input("a|b");
    view.update(cx, |v, _| {
        assert_eq!(
            v.renaming.as_ref().and_then(|r| r.problem),
            Some(NameError::BadChars)
        );
    });
    // Enter is blocked: still editing, nothing sent.
    cx.simulate_keystrokes("enter");
    view.update(cx, |v, _| assert!(v.renaming.is_some()));
    assert!(cx.debug_bounds("pane-rename-box").is_some());

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.update(cx, |v, _| assert!(v.renaming.is_none()));
    assert!(cx.debug_bounds("pane-rename-box").is_none());
    assert!(cx.debug_bounds("pane-name").is_some(), "the name is back");
    assert!(shell.ops().is_empty(), "nothing renamed");
}

/// Search results can't be renamed in the list, so the pane's name stays plain there: a click
/// starts nothing.
#[gpui::test]
fn a_search_results_pane_does_not_rename(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![dir("docs"), file("other.txt", 1)]);
    fs.insert_dir(r"C:\s\docs", vec![file("report.docx", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = open_preview(cx, &fs, &shell, r"C:\s");
    // Search shows a location column too: a wider window (and a narrower pane) keeps the preview
    // on beside it.
    cx.simulate_resize(gpui::size(px(1600.), px(900.)));
    crate::prefs::set_preview_width(Some(px(240.)));

    cx.dispatch_action(FocusSearch);
    cx.simulate_input("report");
    wait_until(cx, &view, "search results", |v| {
        final_hits(v) == ["docs\\report.docx"]
    });
    cx.run_until_parked();
    // The first hit is selected by the results themselves.
    wait_until(cx, &view, "previewed hit", |v| {
        v.preview.as_ref().is_some_and(|p| {
            !matches!(p.body, PreviewBody::Loading(_))
                && p.path.to_string_lossy().ends_with("report.docx")
        })
    });
    cx.run_until_parked();
    assert!(
        view.update(cx, |v, _| v.search_mode),
        "the results are shown"
    );

    let name = cx.debug_bounds("pane-name").expect("the name is drawn");
    cx.simulate_click(name.center(), Modifiers::none());
    cx.run_until_parked();
    view.update(cx, |v, _| assert!(v.renaming.is_none()));
    assert!(cx.debug_bounds("pane-rename-box").is_none());
}
