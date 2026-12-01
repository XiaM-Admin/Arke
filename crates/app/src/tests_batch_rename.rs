//! GPUI tests for the batch rename dialog end to end (`crate::batch_rename`): the menu entry, a
//! find/replace run with its undo and redo, Apply staying open, a conflict stopping Execute, a
//! swap, a multi-line paste of whole names (into a row's field too), a batch split between this
//! machine and a server, a batch in flight keeping the dialog, a tab closing under a run taking
//! the dialog along, and the search results taking the new names.
//!
//! The dialog's own rules are unit-tested in `crate::batch_rename`; these tests drive the
//! workspace, the explorer and the fake shell around it.

use arke_core::batch_rename::{RenameItem, RenameMode, RowStatus};
use gpui::Focusable as _;

use crate::batch_rename::BatchRenameDialog;
use crate::shell::{FileOp, PutBack, Undo};

use super::*;

/// The label the menu gives the dialog.
fn menu_label() -> String {
    t!("menu.batch_rename").into_owned()
}

/// The batch rename dialog the workspace has open, if any.
fn dialog(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Entity<BatchRenameDialog>> {
    ws.update(cx, |ws, _| ws.batch_rename_for_test())
}

/// Waits for the dialog to be open with every folder's sibling names in: the buttons wait for
/// them, so a rule cannot run before.
fn wait_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<BatchRenameDialog> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if let Some(dialog) = dialog(ws, cx)
            && dialog.read_with(cx, |dialog, _| dialog.siblings_ready())
        {
            return dialog;
        }
        assert!(Instant::now() < deadline, "the dialog did not open");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Waits for a batch to run out: nothing left running, and the dialog closed (`open` false) or
/// still up.
fn wait_finished(
    ws: &Entity<Workspace>,
    view: &Entity<Explorer>,
    cx: &mut VisualTestContext,
    open: bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if view.update(cx, |v, _| v.ops_running == 0) && dialog(ws, cx).is_some() == open {
            return;
        }
        assert!(Instant::now() < deadline, "the batch did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Waits for the dialog's sibling names to be in again after a round of renames.
fn wait_siblings_ready(dialog: &Entity<BatchRenameDialog>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if dialog.read_with(cx, |dialog, _| dialog.siblings_ready()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the sibling names did not load again"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The names FakeFs lists in `dir`. The test thread is the UI thread, where FakeFs refuses to
/// work, so this reads from a thread of its own.
fn on_the_fake_disk(fs: &Arc<FakeFs>, dir: &Path) -> Vec<String> {
    let fs = Arc::clone(fs);
    let dir = dir.to_path_buf();
    std::thread::spawn(move || fake_names(&fs, &dir))
        .join()
        .unwrap_or_default()
}

/// Two rows selected in the list, and the row menu open over them.
fn select_and_right_click(view: &Entity<Explorer>, cx: &mut VisualTestContext, rows: [usize; 2]) {
    right_click(view, cx, Some(rows[0]));
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("shift-down");
    right_click(view, cx, Some(rows[1]));
}

/// Case 1: the entry is there for two files, two folders or both, and only for a selection of
/// two or more: one item and the background have no batch rename.
#[gpui::test]
fn the_menu_offers_batch_rename_for_files_folders_and_mixed_selections(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\m",
        vec![
            dir("alpha"),
            dir("beta"),
            file("one.txt", 1),
            file("two.txt", 1),
        ],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\m");
    wait_until(cx, &view, "load", loaded(r"C:\m"));
    // Folders first, then the files.
    assert_eq!(
        view.update(cx, |v, _| names(v)),
        ["alpha", "beta", "one.txt", "two.txt"]
    );
    let offers = |cx: &mut VisualTestContext| {
        menu_labels(&view, cx).is_some_and(|labels| labels.contains(&menu_label()))
    };

    // One file: no entry.
    right_click(&view, cx, Some(2));
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["one.txt"]);
    assert!(!offers(cx), "one file offers no batch rename");
    cx.simulate_keystrokes("escape");

    // Two files: the entry is there.
    cx.simulate_keystrokes("shift-down");
    assert_eq!(
        view.update(cx, |v, _| selected_names(v)),
        ["one.txt", "two.txt"]
    );
    right_click(&view, cx, Some(3));
    assert!(offers(cx), "two files offer the batch rename");
    cx.simulate_keystrokes("escape");

    // Two folders.
    right_click(&view, cx, Some(0));
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["alpha"]);
    cx.simulate_keystrokes("escape shift-down");
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["alpha", "beta"]);
    right_click(&view, cx, Some(1));
    assert!(offers(cx), "two folders offer the batch rename");
    cx.simulate_keystrokes("escape");

    // A folder and a file: the empty space clears the two folders first.
    right_click(&view, cx, None);
    cx.simulate_keystrokes("escape");
    right_click(&view, cx, Some(1));
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["beta"]);
    cx.simulate_keystrokes("escape shift-down");
    assert_eq!(
        view.update(cx, |v, _| selected_names(v)),
        ["beta", "one.txt"]
    );
    right_click(&view, cx, Some(2));
    assert!(offers(cx), "a folder and a file offer the batch rename");
    cx.simulate_keystrokes("escape");

    // The background, with nothing selected.
    right_click(&view, cx, None);
    assert!(view.update(cx, |v, _| v.selection.is_empty()));
    assert!(!offers(cx), "the background offers no batch rename");
}

/// Case 1 in the search results, which are the one place the button row cannot rename from:
/// two selected hits offer the entry.
#[gpui::test]
fn the_search_results_offer_batch_rename_for_two_hits(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![dir("a"), dir("b"), file("other.txt", 1)]);
    fs.insert_dir(r"C:\s\a", vec![file("report_a.txt", 1)]);
    fs.insert_dir(r"C:\s\b", vec![file("report_b.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\s");
    wait_until(cx, &view, "load", loaded(r"C:\s"));
    cx.dispatch_action(FocusSearch);
    cx.simulate_input("report");
    wait_until(cx, &view, "search results", |v| final_hits(v).len() == 2);

    // One hit: no entry.
    right_click(&view, cx, Some(0));
    let labels = menu_labels(&view, cx).expect("the hit menu");
    assert!(!labels.contains(&menu_label()), "{labels:?}");
    cx.simulate_keystrokes("escape");

    // Both hits: the entry is there.
    cx.simulate_keystrokes("down ctrl-a");
    right_click(&view, cx, Some(1));
    let labels = menu_labels(&view, cx).expect("the hit menu");
    assert!(labels.contains(&menu_label()), "{labels:?}");
}

/// Case 2: a find/replace rule runs from the menu's dialog, closes it, renames on the fake disk,
/// and Ctrl+Z then Ctrl+Y put the name back and take it again.
#[gpui::test]
fn find_replace_runs_then_ctrl_z_and_ctrl_y_put_the_name_back_and_on(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let dir_path = Path::new(r"C:\fr");
    fs.insert_dir(dir_path, vec![file("a.txt", 1), file("b.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\fr");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\fr"));
    wait_watcher(&fs, dir_path);

    select_and_right_click(&view, cx, [0, 1]);
    assert_eq!(
        view.update(cx, |v, _| selected_names(v)),
        ["a.txt", "b.txt"]
    );
    run_command(&view, cx, MenuCommand::BatchRename);
    let dialog = wait_open(&ws, cx);

    // "a" -> "c": a.txt becomes c.txt, b.txt has no "a" and stays.
    dialog.update(cx, |dialog, cx| {
        dialog.set_find_rule("a", "c", false, false, cx);
    });
    assert!(dialog.update(cx, |dialog, _| dialog.execute_enabled()));
    dialog.update(cx, |dialog, cx| dialog.submit_action(true, cx));
    wait_finished(&ws, &view, cx, false);
    wait_until(cx, &view, "renamed", |v| {
        v.ops_running == 0 && names(v) == ["b.txt", "c.txt"]
    });
    let rename = FileOp::RenameMany {
        items: vec![(dir_path.join("a.txt"), "c.txt".to_owned())],
    };
    assert_eq!(shell.ops(), vec![rename.clone()]);

    // Ctrl+Z puts a.txt back ...
    cx.simulate_keystrokes("ctrl-z");
    wait_shell("undo", || shell.undone.lock().len() == 1);
    assert_eq!(
        *shell.undone.lock(),
        [Undo::PutBack(vec![PutBack {
            now: dir_path.join("c.txt").to_string_lossy().into_owned(),
            parent: dir_path.to_path_buf(),
            name: "a.txt".to_owned(),
        }])]
    );
    wait_until(cx, &view, "undo done", |v| v.ops_running == 0);

    // ... and Ctrl+Y renames it again.
    cx.simulate_keystrokes("ctrl-y");
    wait_shell("redo", || shell.ops().len() == 2);
    assert_eq!(shell.ops(), vec![rename.clone(), rename]);
    wait_until(cx, &view, "redo done", |v| v.ops_running == 0);
}

/// Case 3: Apply stays in the dialog, which shows the names the batch gave the rows, and the
/// same rule no longer changes anything.
#[gpui::test]
fn apply_keeps_the_dialog_open_with_the_new_names(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let dir_path = Path::new(r"C:\ap");
    fs.insert_dir(dir_path, vec![file("a.txt", 1), file("b.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\ap");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\ap"));
    wait_watcher(&fs, dir_path);

    select_and_right_click(&view, cx, [0, 1]);
    run_command(&view, cx, MenuCommand::BatchRename);
    let dialog = wait_open(&ws, cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_find_rule("a", "z", false, false, cx);
    });
    dialog.update(cx, |dialog, cx| dialog.submit_action(false, cx));
    wait_until(cx, &view, "applied", |v| {
        v.ops_running == 0 && names(v) == ["b.txt", "z.txt"]
    });
    wait_finished(&ws, &view, cx, true);

    // The dialog is still up, with the rows under their new names.
    let rows = dialog.update(cx, |dialog, _| dialog.preview_rows());
    assert_eq!(rows[0].old_name, "z.txt");
    assert_eq!(rows[1].old_name, "b.txt");
    assert_eq!(rows[0].status, RowStatus::Unchanged);
    assert_eq!(rows[1].status, RowStatus::Unchanged);
    assert!(dialog.update(cx, |dialog, _| dialog.changes()).is_empty());
    assert!(!dialog.update(cx, |dialog, _| dialog.execute_enabled()));

    // The next round checks against the names the folder holds now: a.txt, which the first round
    // vacated, is free again (the snapshot read when the dialog opened still had it).
    wait_siblings_ready(&dialog, cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_find_rule("z", "a", false, false, cx);
    });
    assert_eq!(
        dialog.update(cx, |dialog, _| dialog.changes()),
        [(PathBuf::from(r"C:\ap\z.txt"), "a.txt".to_owned())]
    );
    assert!(dialog.update(cx, |dialog, _| dialog.execute_enabled()));
}

/// Case 4: a target name already in the folder stops Execute, and a row the rule leaves alone is
/// not flagged: only the rows it changes count.
#[gpui::test]
fn a_taken_name_disables_execute_and_unchanged_rows_are_not_flagged(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\cf",
        vec![file("a.txt", 1), file("b.txt", 1), file("taken.txt", 1)],
    );
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\cf");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\cf"));

    select_and_right_click(&view, cx, [0, 1]);
    run_command(&view, cx, MenuCommand::BatchRename);
    let dialog = wait_open(&ws, cx);

    // a.txt -> taken.txt, which the folder already has; b.txt has no "a".
    dialog.update(cx, |dialog, cx| {
        dialog.set_find_rule("a", "taken", false, false, cx);
    });
    let rows = dialog.update(cx, |dialog, _| dialog.preview_rows());
    assert_eq!(rows[0].status, RowStatus::ConflictExisting);
    assert_eq!(rows[1].status, RowStatus::Unchanged);
    assert!(!dialog.update(cx, |dialog, _| dialog.execute_enabled()));

    // A free target: the taken name was the only thing in the way, and only a.txt changes.
    dialog.update(cx, |dialog, cx| {
        dialog.set_find_rule("a", "q", false, false, cx);
    });
    let rows = dialog.update(cx, |dialog, _| dialog.preview_rows());
    assert_eq!(rows[0].status, RowStatus::Changed);
    assert_eq!(rows[1].status, RowStatus::Unchanged);
    assert!(dialog.update(cx, |dialog, _| dialog.execute_enabled()));
    assert_eq!(
        dialog.update(cx, |dialog, _| dialog.changes()),
        [(PathBuf::from(r"C:\cf\a.txt"), "q.txt".to_owned())]
    );
}

/// Case 5: a swap of two names runs through the staging plan (both files are still there
/// afterwards) and undoes as one step holding both rows.
#[gpui::test]
fn a_swap_of_two_names_runs_and_undoes_as_one_step(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let dir_path = Path::new(r"C:\sw");
    fs.insert_dir(dir_path, vec![file("a.txt", 10), file("b.txt", 20)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\sw");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\sw"));

    select_and_right_click(&view, cx, [0, 1]);
    run_command(&view, cx, MenuCommand::BatchRename);
    let dialog = wait_open(&ws, cx);
    let order = dialog.update(cx, |dialog, _| dialog.display_order());
    dialog.update(cx, |dialog, cx| {
        dialog.switch_mode(RenameMode::Manual, cx);
        dialog.set_manual_edits(
            &[
                (order[0], "b.txt".to_owned()),
                (order[1], "a.txt".to_owned()),
            ],
            cx,
        );
    });
    assert!(dialog.update(cx, |dialog, _| dialog.execute_enabled()));
    dialog.update(cx, |dialog, cx| dialog.submit_action(true, cx));
    wait_finished(&ws, &view, cx, false);

    // One operation for the pair, as the dialog listed them.
    assert_eq!(
        shell.ops(),
        [FileOp::RenameMany {
            items: vec![
                (dir_path.join("a.txt"), "b.txt".to_owned()),
                (dir_path.join("b.txt"), "a.txt".to_owned()),
            ],
        }]
    );
    // Both files are still on the disk, and no staging name was left behind.
    let mut left = on_the_fake_disk(&fs, dir_path);
    left.sort();
    assert_eq!(left, ["a.txt", "b.txt"]);
    // Undo takes both rows back in one step.
    let undo = Undo::PutBack(vec![
        PutBack {
            now: dir_path.join("b.txt").to_string_lossy().into_owned(),
            parent: dir_path.to_path_buf(),
            name: "a.txt".to_owned(),
        },
        PutBack {
            now: dir_path.join("a.txt").to_string_lossy().into_owned(),
            parent: dir_path.to_path_buf(),
            name: "b.txt".to_owned(),
        },
    ]);
    cx.simulate_keystrokes("ctrl-z");
    wait_shell("undo", || shell.undone.lock().len() == 1);
    assert_eq!(*shell.undone.lock(), [undo]);
}

/// Case 6: a multi-line paste fills whole names from the focused row down: no extension is added
/// and lines beyond the last row are dropped.
#[gpui::test]
fn a_multiline_paste_fills_whole_names_down_the_rows(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\ps", vec![file("a.txt", 1), file("b.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\ps");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\ps"));

    select_and_right_click(&view, cx, [0, 1]);
    run_command(&view, cx, MenuCommand::BatchRename);
    let dialog = wait_open(&ws, cx);
    let first = dialog.update(cx, |dialog, _| dialog.display_order())[0];
    dialog.update(cx, |dialog, cx| dialog.switch_mode(RenameMode::Manual, cx));
    let line = dialog.update(cx, |dialog, cx| {
        dialog.paste_into_row(first, "x.md\ny\nz.md", cx)
    });
    assert_eq!(line, Some("x.md".to_owned()));

    let rows = dialog.update(cx, |dialog, _| dialog.preview_rows());
    assert_eq!(rows[0].old_name, "a.txt");
    assert_eq!(rows[0].new_name, "x.md", "an extension is not touched");
    assert_eq!(rows[1].new_name, "y", "and not added either");
    assert_eq!(rows[0].status, RowStatus::Changed);
    assert_eq!(rows[1].status, RowStatus::Changed);
    assert_eq!(
        dialog.update(cx, |dialog, _| dialog.changes()),
        [
            (PathBuf::from(r"C:\ps\a.txt"), "x.md".to_owned()),
            (PathBuf::from(r"C:\ps\b.txt"), "y".to_owned()),
        ]
    );
}

/// Case 6b: the same paste inside a row's own field replaces that row's whole name with the line
/// it takes, instead of landing at the caret.
#[gpui::test]
fn a_multiline_paste_in_a_manual_field_replaces_that_rows_whole_name(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\pm", vec![file("a.txt", 1), file("b.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\pm");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\pm"));

    select_and_right_click(&view, cx, [0, 1]);
    run_command(&view, cx, MenuCommand::BatchRename);
    let dialog = wait_open(&ws, cx);
    let first = dialog.update(cx, |dialog, _| dialog.display_order())[0];
    // The manual page builds the row fields when it draws.
    dialog.update(cx, |dialog, cx| dialog.switch_mode(RenameMode::Manual, cx));
    cx.run_until_parked();
    let field = dialog
        .update(cx, |dialog, _| dialog.manual_field_for_test(first))
        .expect("the first row's field is drawn");
    assert_eq!(
        field.read_with(cx, |field, _| field.text().to_owned()),
        "a.txt"
    );
    // The keyboard goes to the field, as a click on the row would put it there.
    cx.update(|window, cx| {
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.run_until_parked();

    cx.write_to_clipboard(gpui::ClipboardItem::new_string("x.md\ny.md".into()));
    cx.simulate_keystrokes("ctrl-v");
    cx.run_until_parked();

    assert_eq!(
        field.read_with(cx, |field, _| field.text().to_owned()),
        "x.md",
        "the row's whole name, not the clipboard line added to it"
    );
    let rows = dialog.update(cx, |dialog, _| dialog.preview_rows());
    assert_eq!(rows[0].new_name, "x.md");
    assert_eq!(rows[1].new_name, "y.md", "and the row below takes its line");
    assert_eq!(
        dialog.update(cx, |dialog, _| dialog.changes()),
        [
            (PathBuf::from(r"C:\pm\a.txt"), "x.md".to_owned()),
            (PathBuf::from(r"C:\pm\b.txt"), "y.md".to_owned()),
        ]
    );
}

/// Case 7: a batch with rows on this machine and rows on a server runs as two operations, the
/// local one first, and only its rows can be undone.
#[gpui::test]
fn a_batch_of_this_machines_rows_and_a_servers_runs_local_first(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\mx", vec![file("one-1.txt", 1), file("two-1.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\mx");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\mx"));

    let item = |id: u64, path: &str, name: &str| RenameItem {
        id,
        path: PathBuf::from(path),
        name: name.to_owned(),
        is_dir: false,
        size: 0,
        modified: None,
        created: None,
    };
    // Two rows here and two on a server: a folder the explorer cannot list in a test, so they
    // are handed to the dialog as the search results would be.
    let items = vec![
        item(1, r"C:\mx\one-1.txt", "one-1.txt"),
        item(2, r"C:\mx\two-1.txt", "two-1.txt"),
        item(3, "sftp://nas/docs/three-1.txt", "three-1.txt"),
        item(4, "sftp://nas/docs/four-1.txt", "four-1.txt"),
    ];
    view.update(cx, |_, cx| cx.emit(ExplorerEvent::BatchRename { items }));
    let dialog = wait_open(&ws, cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_find_rule("-", "_", false, false, cx);
    });
    assert!(dialog.update(cx, |dialog, _| dialog.execute_enabled()));
    dialog.update(cx, |dialog, cx| dialog.submit_action(true, cx));
    wait_finished(&ws, &view, cx, false);

    // This machine's rows first, the server's right after.
    assert_eq!(
        shell.ops(),
        [
            FileOp::RenameMany {
                items: vec![
                    (PathBuf::from(r"C:\mx\one-1.txt"), "one_1.txt".to_owned()),
                    (PathBuf::from(r"C:\mx\two-1.txt"), "two_1.txt".to_owned()),
                ],
            },
            FileOp::RenameMany {
                items: vec![
                    (
                        PathBuf::from("sftp://nas/docs/three-1.txt"),
                        "three_1.txt".to_owned(),
                    ),
                    (
                        PathBuf::from("sftp://nas/docs/four-1.txt"),
                        "four_1.txt".to_owned(),
                    ),
                ],
            },
        ]
    );
    // Ctrl+Z has this machine's two rows and nothing else: servers take no undo.
    cx.simulate_keystrokes("ctrl-z");
    wait_shell("undo", || shell.undone.lock().len() == 1);
    assert_eq!(
        *shell.undone.lock(),
        [Undo::PutBack(vec![
            PutBack {
                now: r"C:\mx\one_1.txt".to_owned(),
                parent: PathBuf::from(r"C:\mx"),
                name: "one-1.txt".to_owned(),
            },
            PutBack {
                now: r"C:\mx\two_1.txt".to_owned(),
                parent: PathBuf::from(r"C:\mx"),
                name: "two-1.txt".to_owned(),
            },
        ])]
    );
    wait_until(cx, &view, "undo done", |v| v.ops_running == 0);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert_eq!(shell.undone.lock().len(), 1, "the server's rows left none");
}

/// Case 8: a rename in the search results gives the hits their new names and keeps the walk's
/// late hits under the old path out, as a move does.
#[gpui::test]
fn renamed_search_hits_take_their_new_names_and_drop_the_old_paths(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\sr",
        vec![dir("docs"), dir("notes"), file("other.txt", 1)],
    );
    fs.insert_dir(r"C:\sr\docs", vec![file("report.txt", 1)]);
    fs.insert_dir(r"C:\sr\notes", vec![file("report.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\sr");
    wait_until(cx, &view, "load", loaded(r"C:\sr"));
    cx.dispatch_action(FocusSearch);
    cx.simulate_input("report");
    wait_until(cx, &view, "search results", |v| final_hits(v).len() == 2);

    let renamed = [(
        PathBuf::from(r"C:\sr\docs\report.txt"),
        "summary.txt".to_owned(),
    )];
    view.update(cx, |v, cx| v.rename_search_hits(&renamed, cx));
    cx.run_until_parked();

    let hits = view.update(cx, |v, _| final_hits(v));
    assert!(hits.contains(&r"docs\summary.txt".to_string()), "{hits:?}");
    assert!(hits.contains(&r"notes\report.txt".to_string()), "{hits:?}");
    assert!(
        !hits.contains(&r"docs\report.txt".to_string()),
        "the old name left the results: {hits:?}"
    );
    let entry_names = view.update(cx, |v, _| {
        v.search_results.as_ref().map_or_default(|results| {
            results
                .hits
                .iter()
                .map(|hit| hit.entry.name.to_string())
                .collect::<Vec<String>>()
        })
    });
    assert!(
        entry_names.contains(&"summary.txt".to_owned()),
        "{entry_names:?}"
    );
    // The walk's late hits under the old path are dropped, like a move's.
    assert_eq!(
        view.update(cx, |v, _| v.search_gone_for_test().to_vec()),
        [PathBuf::from(r"C:\sr\docs\report.txt")]
    );
}

/// Case 9: while a batch runs the dialog stays where it is: Esc, the x and the veil do nothing,
/// and a second press sends nothing (the workspace has one batch slot). An idle dialog closes as
/// ever.
#[gpui::test]
fn a_batch_in_flight_keeps_the_dialog_and_takes_no_second_batch(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\if", vec![file("a.txt", 1), file("b.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\if");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\if"));

    // The batch waits here for the test before it goes on.
    let (let_go, waiting) = flume::bounded::<()>(1);
    *shell.on_op.lock() = Some(Box::new(move |op| {
        if matches!(op, FileOp::RenameMany { .. }) {
            let _ = waiting.recv();
        }
    }));

    select_and_right_click(&view, cx, [0, 1]);
    run_command(&view, cx, MenuCommand::BatchRename);
    let running = wait_open(&ws, cx);
    running.update(cx, |dialog, cx| {
        dialog.set_find_rule("a", "z", false, false, cx);
    });
    running.update(cx, |dialog, cx| dialog.submit_action(true, cx));
    cx.run_until_parked();
    assert_eq!(view.update(cx, |v, _| v.ops_running), 1, "the batch runs");

    // Esc, the x and a click on the veil leave it be: closing would leave the run's report with
    // no dialog, and a second dialog would share the single batch slot.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        dialog(&ws, cx).is_some(),
        "Esc leaves a running batch alone"
    );
    let close = cx
        .debug_bounds("batch-rename-close")
        .expect("the x is drawn");
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(dialog(&ws, cx).is_some(), "so does the x");
    cx.simulate_click(
        gpui::point(gpui::px(3.), gpui::px(3.)),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(dialog(&ws, cx).is_some(), "and the veil");

    // A second press of Execute sends nothing: the run in flight is the only one.
    running.update(cx, |dialog, cx| dialog.submit_action(true, cx));
    cx.run_until_parked();
    assert_eq!(shell.ops().len(), 1, "one batch only");

    // Done: the dialog closes as the run asked.
    let_go.send(()).expect("the batch is still waiting");
    wait_finished(&ws, &view, cx, false);

    // An idle dialog closes on Esc, so the guard above is what kept it open.
    select_and_right_click(&view, cx, [0, 1]);
    run_command(&view, cx, MenuCommand::BatchRename);
    wait_open(&ws, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(dialog(&ws, cx).is_none(), "an idle dialog closes on Esc");
}

/// Case 10: closing the tab a batch runs in takes the dialog with it. Its report can never come
/// (the explorer went with the tab), and a running dialog refuses to close, so nothing else
/// would ever dismiss it.
#[gpui::test]
fn closing_the_source_tab_takes_a_running_dialog_with_it(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\ct", vec![file("a.txt", 1), file("b.txt", 1)]);
    fs.insert_dir(r"C:\ct2", vec![file("c.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\ct");

    // The batch waits at the shell, so the tab closes under a run in flight.
    let (let_go, waiting) = flume::bounded::<()>(1);
    *shell.on_op.lock() = Some(Box::new(move |op| {
        if matches!(op, FileOp::RenameMany { .. }) {
            let _ = waiting.recv();
        }
    }));

    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &first, "load", loaded(r"C:\ct"));
    select_and_right_click(&first, cx, [0, 1]);
    run_command(&first, cx, MenuCommand::BatchRename);
    let running = wait_open(&ws, cx);
    running.update(cx, |dialog, cx| {
        dialog.set_find_rule("a", "z", false, false, cx);
    });
    running.update(cx, |dialog, cx| dialog.submit_action(true, cx));
    cx.run_until_parked();
    assert_eq!(first.update(cx, |v, _| v.ops_running), 1, "the batch runs");

    // A tab next to it keeps the window open, then the batch's tab goes. Nothing of the test
    // may hold the explorer or the dialog, or the explorer is never released.
    cx.update(|window, cx| {
        ws.update(cx, |ws, cx| {
            ws.open_tab(PathBuf::from(r"C:\ct2"), 1, true, window, cx);
        });
    });
    drop(first);
    drop(running);
    cx.update(|window, cx| ws.update(cx, |ws, cx| ws.close_tab(0, window, cx)));
    cx.run_until_parked();
    assert!(dialog(&ws, cx).is_none(), "the dialog went with its tab");

    // The run ends with nobody to report to: no panic, and the slot stays free.
    let_go.send(()).expect("the batch is still waiting");
    cx.run_until_parked();
    assert!(dialog(&ws, cx).is_none());
}
