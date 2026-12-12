//! GPUI tests for renaming from Quick Look's title: a click on the name turns it into the same
//! box a row gets, drawn in the card's header, and Enter commits as F2 does.

use super::*;
use crate::explorer::PreviewBody;
use gpui::{Focusable, Modifiers, point, px};

fn previewed(v: &Explorer) -> bool {
    v.preview
        .as_ref()
        .is_some_and(|p| !matches!(p.body, PreviewBody::Loading(_)))
}

/// The list takes the keyboard back (a search box otherwise keeps the keys).
fn focus_list(view: &Entity<Explorer>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |v, cx| window.focus(&v.focus_handle(cx), cx));
    });
    cx.run_until_parked();
}

/// Quick Look open on the first item of `dir`.
fn open_look<'a>(
    cx: &'a mut TestAppContext,
    fs: &Arc<FakeFs>,
    shell: &Arc<FakeShell>,
    dir: &'a str,
) -> (Entity<Explorer>, &'a mut VisualTestContext) {
    let (view, cx) = setup(cx, Arc::clone(fs), Arc::clone(shell), dir);
    wait_until(cx, &view, "load", loaded(dir));
    wait_watcher(fs, Path::new(dir));
    cx.simulate_resize(gpui::size(px(1200.), px(900.)));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "previewed", |v| v.quick_look && previewed(v));
    cx.run_until_parked();
    (view, cx)
}

/// Clicking the name in Quick Look opens the box in the header (not in the row), and Enter
/// renames.
#[gpui::test]
fn clicking_the_quick_look_name_renames_in_place(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("report.docx", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (view, cx) = open_look(cx, &fs, &shell, r"C:\p");

    let name = cx
        .debug_bounds("ql-name")
        .expect("Quick Look shows its name");
    cx.simulate_click(name.center(), Modifiers::none());
    cx.run_until_parked();

    view.update(cx, |v, _| {
        let renaming = v.renaming.as_ref().expect("renaming from Quick Look");
        assert!(renaming.look);
        assert!(!renaming.pane);
        assert_eq!(&*renaming.name, "report.docx");
    });
    assert!(
        cx.debug_bounds("ql-rename-box").is_some(),
        "the box is in the header"
    );
    // Half the title's width, not all of it: stretched across the title the box read as a
    // search field.
    let header = cx
        .debug_bounds("ql-header-static")
        .expect("the title bar is drawn");
    let boxed = cx
        .debug_bounds("ql-rename-box")
        .expect("the box is in the header");
    assert!(
        boxed.size.width < header.size.width * 0.5,
        "the box takes half the name's room: {:?} of {:?}",
        boxed.size.width,
        header.size.width
    );
    assert!(
        boxed.size.width > header.size.width * 0.3,
        "the box still holds a name: {:?} of {:?}",
        boxed.size.width,
        header.size.width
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
    assert!(cx.debug_bounds("ql-rename-box").is_none());
    wait_until(cx, &view, "Quick Look shows the new name", |v| {
        v.preview
            .as_ref()
            .is_some_and(|p| p.entry.name.to_string() == "summary.docx")
    });
    cx.run_until_parked();
}

/// A name the box refuses keeps it open with the reason on the details line; Esc restores the
/// plain name.
#[gpui::test]
fn a_bad_name_stays_in_the_quick_look_box(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("report.docx", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (view, cx) = open_look(cx, &fs, &shell, r"C:\p");

    let name = cx.debug_bounds("ql-name").expect("the name is drawn");
    cx.simulate_click(name.center(), Modifiers::none());
    cx.run_until_parked();

    cx.simulate_input("a|b");
    view.update(cx, |v, _| {
        assert_eq!(
            v.renaming.as_ref().and_then(|r| r.problem),
            Some(NameError::BadChars)
        );
    });
    assert!(
        cx.debug_bounds("ql-name-problem").is_some(),
        "the reason is on the details line"
    );
    // Enter is blocked: still editing, nothing sent.
    cx.simulate_keystrokes("enter");
    view.update(cx, |v, _| assert!(v.renaming.is_some()));
    assert!(cx.debug_bounds("ql-rename-box").is_some());

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.update(cx, |v, _| assert!(v.renaming.is_none()));
    assert!(cx.debug_bounds("ql-rename-box").is_none());
    assert!(cx.debug_bounds("ql-name").is_some(), "the name is back");
    assert!(shell.ops().is_empty(), "nothing renamed");
}

/// Search results can't be renamed in the list, so Quick Look's name stays plain there: a click
/// starts nothing.
#[gpui::test]
fn a_search_results_quick_look_does_not_rename(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![dir("docs"), file("other.txt", 1)]);
    fs.insert_dir(r"C:\s\docs", vec![file("report.docx", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\s");
    wait_until(cx, &view, "load", loaded(r"C:\s"));
    cx.simulate_resize(gpui::size(px(1200.), px(900.)));

    cx.dispatch_action(FocusSearch);
    cx.simulate_input("report");
    wait_until(cx, &view, "search results", |v| {
        final_hits(v) == ["docs\\report.docx"]
    });
    cx.run_until_parked();
    assert!(
        view.update(cx, |v, _| v.search_mode),
        "the results are shown"
    );

    focus_list(&view, cx);
    cx.simulate_keystrokes("space");
    wait_until(cx, &view, "Quick Look open on the hit", |v| {
        v.quick_look
            && v.preview.as_ref().is_some_and(|p| {
                !matches!(p.body, PreviewBody::Loading(_))
                    && p.path.to_string_lossy().ends_with("report.docx")
            })
    });
    cx.run_until_parked();

    let name = cx.debug_bounds("ql-name").expect("the name is drawn");
    cx.simulate_click(name.center(), Modifiers::none());
    cx.run_until_parked();
    view.update(cx, |v, _| assert!(v.renaming.is_none()));
    assert!(cx.debug_bounds("ql-rename-box").is_none());
}

/// Dismissing Quick Look while the box is open drops the edit and gives the keyboard back to the
/// list: the next arrow moves the cursor again.
#[gpui::test]
fn dismissing_quick_look_drops_the_edit(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("a.docx", 1), file("b.docx", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (view, cx) = open_look(cx, &fs, &shell, r"C:\p");

    let name = cx.debug_bounds("ql-name").expect("the name is drawn");
    cx.simulate_click(name.center(), Modifiers::none());
    cx.run_until_parked();
    cx.simulate_input("stale");
    let cursor = view.update(cx, |v, _| v.cursor);
    assert!(cursor.is_some());

    // The dimmed window, outside the card (which keeps margins on every side).
    cx.simulate_click(point(px(20.), px(20.)), Modifiers::none());
    cx.run_until_parked();
    view.update(cx, |v, _| {
        assert!(!v.quick_look);
        assert!(v.renaming.is_none());
    });

    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_ne!(
        view.update(cx, |v, _| v.cursor),
        cursor,
        "the list takes the keyboard back"
    );
    assert!(shell.ops().is_empty(), "the edit was not committed");
}
