//! GPUI tests for the shelf's password (`crate::shelf_lock`): a stored password sealing every
//! start, the sealed sidebar and its notice, unlocking with a wrong and then the right password, a
//! check that lands after Escape, locking again, changing and removing the password, and the reset
//! for a forgotten one.

use super::*;
use crate::shelf::{LockConfig, ShelfStore, make_lock_config, verify_lock};
use crate::shelf_lock::ShelfLockDialog;
use gpui::{Modifiers, MouseButton};

/// A `shelf.json` holding `items` and, when given, a password.
fn shelf_file(items: &[(&str, bool)], password: Option<&str>) -> Vec<u8> {
    let items: Vec<serde_json::Value> = items
        .iter()
        .map(|(path, is_dir)| serde_json::json!({ "path": path, "is_dir": is_dir }))
        .collect();
    let mut file = serde_json::json!({ "version": 2, "items": items });
    if let Some(password) = password {
        file["lock"] = serde_json::to_value(make_lock_config(password)).unwrap();
    }
    serde_json::to_vec(&file).unwrap()
}

/// Starts the session from a file's bytes, as the app does once its background read lands.
fn start(cx: &mut VisualTestContext, items: &[(&str, bool)], password: Option<&str>) {
    let bytes = shelf_file(items, password);
    cx.update(|_, cx| {
        ShelfStore::global(cx).update(cx, |store, cx| store.load_for_test(&bytes, cx));
    });
    cx.run_until_parked();
}

fn items_on_shelf(cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| ShelfStore::global(cx).read(cx).shelf().len())
}

fn locked(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| ShelfStore::global(cx).read(cx).locked())
}

fn lock_config(cx: &mut VisualTestContext) -> Option<LockConfig> {
    cx.update(|_, cx| ShelfStore::global(cx).read(cx).lock_config().cloned())
}

fn refresh(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn dialog(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Entity<ShelfLockDialog>> {
    ws.update(cx, |ws, _| ws.shelf_lock_for_test())
}

/// Waits for the shelf's state to satisfy `pred`, keeping the UI going: hashing runs on a thread
/// of its own.
fn wait_state(
    cx: &mut VisualTestContext,
    what: &str,
    mut pred: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if pred(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Waits for the dialog to be open or closed (`open`).
fn wait_dialog(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    open: bool,
) -> Option<Entity<ShelfLockDialog>> {
    wait_state(cx, &format!("the dialog open: {open}"), |cx| {
        dialog(ws, cx).is_some() == open
    });
    dialog(ws, cx)
}

/// Types a password into both entries and presses Enter.
fn enter(dialog: &Entity<ShelfLockDialog>, cx: &mut VisualTestContext, password: &str) {
    dialog.update(cx, |dialog, cx| {
        dialog.type_for_test(password, cx);
        dialog.submit_for_test(cx);
    });
}

fn menu(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.update(cx, |ws, cx| ws.shelf_menu_labels_for_test(cx))
}

/// Takes the shelf's menu row with this label, as a right click on its row would.
fn pick(ws: &Entity<Workspace>, cx: &mut VisualTestContext, label: String) {
    let labels = menu(ws, cx);
    let ix = labels
        .iter()
        .position(|row| *row == label)
        .unwrap_or_else(|| panic!("{label} in the shelf's menu: {labels:?}"));
    ws.update_in(cx, |ws, window, cx| {
        ws.pick_shelf_row_for_test(ix, window, cx);
    });
    cx.run_until_parked();
}

fn open_shelf(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, Workspace::toggle_shelf_for_test);
    refresh(cx);
}

/// The names `dir` holds, read off the UI thread (`FakeFs` refuses to work on it).
fn on_the_disk(fs: &Arc<FakeFs>, dir: &Path) -> Vec<String> {
    let fs = Arc::clone(fs);
    let dir = dir.to_path_buf();
    std::thread::spawn(move || fake_names(&fs, &dir))
        .join()
        .unwrap_or_default()
}

/// Two files on the shelf behind a password, in a workspace showing their folder.
#[allow(
    clippy::type_complexity,
    reason = "the fixture's four parts, read at the call site"
)]
fn sealed(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<Explorer>,
    Arc<FakeFs>,
    Arc<FakeShell>,
    &mut VisualTestContext,
) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![file("a.txt", 1), file("b.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\s");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\s"));
    start(
        cx,
        &[(r"C:\s\a.txt", false), (r"C:\s\b.txt", false)],
        Some("hunter2"),
    );
    (ws, view, fs, shell, cx)
}

/// A shelf file with a password starts sealed: no item name, count or action is drawn anywhere,
/// the menu offers the way in only, and every way of adding is refused with a notice.
#[gpui::test]
fn a_stored_password_starts_the_shelf_sealed(cx: &mut TestAppContext) {
    let (ws, view, _fs, shell, cx) = sealed(cx);
    // The items are held, but nobody sees them.
    assert_eq!(items_on_shelf(cx), 2);
    assert!(locked(cx));
    assert!(lock_config(cx).is_some());

    open_shelf(&ws, cx);
    assert!(cx.debug_bounds("shelf-locked").is_some(), "the padlock");
    assert!(cx.debug_bounds("shelf-item-0").is_none(), "no item row");
    assert!(cx.debug_bounds("shelf-item-1").is_none());
    assert!(cx.debug_bounds("shelf-copy-here").is_none());
    assert!(cx.debug_bounds("shelf-unlock").is_some());
    assert!(cx.debug_bounds("shelf-forgot-password").is_some());
    assert_eq!(menu(&ws, cx), [t!("shelf.unlock").into_owned()]);

    // Ctrl+Shift+A is refused with the notice; a drop that got through changes nothing either.
    cx.simulate_keystrokes("ctrl-a ctrl-shift-a");
    assert_eq!(
        view.update(cx, |v, _| v.notice.clone()),
        Some(t!("shelf.locked_notice").into_owned())
    );
    assert_eq!(items_on_shelf(cx), 2);
    view.update(cx, |v, _| v.notice = None);
    view.update(cx, |v, cx| {
        v.add_dropped_to_shelf(vec![(PathBuf::from(r"C:\s\a.txt"), false)], cx);
    });
    assert_eq!(
        view.update(cx, |v, _| v.notice.clone()),
        Some(t!("shelf.locked_notice").into_owned())
    );
    assert_eq!(items_on_shelf(cx), 2);

    // "Copy here" copies nothing.
    view.update(cx, |v, _| v.notice = None);
    view.update(cx, |v, cx| v.shelf_to_here(false, cx));
    assert_eq!(
        view.update(cx, |v, _| v.notice.clone()),
        Some(t!("shelf.locked_notice").into_owned())
    );
    assert!(shell.ops().is_empty());
}

/// A password set before the file's background read lands wins over the file's lock but not over
/// its items: the shelf comes up sealed with the items the file held.
#[gpui::test]
fn a_password_set_before_the_file_arrives_keeps_its_items(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\s");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\s"));
    cx.update(|_, cx| {
        ShelfStore::global(cx).update(cx, |store, cx| {
            store.set_lock(make_lock_config("hunter2"), true, cx);
        });
    });
    assert!(locked(cx));
    start(cx, &[(r"C:\s\a.txt", false)], None);
    assert_eq!(items_on_shelf(cx), 1, "the file's items still load");
    assert!(
        locked(cx),
        "the password set before the read still seals it"
    );
    let config = lock_config(cx).expect("the password set before the read is kept");
    assert!(verify_lock(&config, "hunter2"));
}

/// A wrong password keeps the dialog, saying so; the right one shows the items at once.
#[gpui::test]
fn a_wrong_password_stays_asking_and_the_right_one_opens_the_shelf(cx: &mut TestAppContext) {
    let (ws, _view, _fs, _shell, cx) = sealed(cx);
    open_shelf(&ws, cx);
    pick(&ws, cx, t!("shelf.unlock").into_owned());
    let open = wait_dialog(&ws, cx, true).expect("the dialog opens");

    enter(&open, cx, "guess");
    wait_state(cx, "the wrong password said", |cx| {
        dialog(&ws, cx).is_some_and(|d| d.read_with(cx, |d, _| d.wrong_for_test()))
    });
    assert!(locked(cx), "a wrong password unlocks nothing");
    assert!(dialog(&ws, cx).is_some(), "the dialog stays");

    enter(&open, cx, "hunter2");
    wait_dialog(&ws, cx, false);
    assert!(!locked(cx));
    refresh(cx);
    assert!(cx.debug_bounds("shelf-item-0").is_some());
    assert!(cx.debug_bounds("shelf-item-1").is_some());
    assert!(cx.debug_bounds("shelf-locked").is_none());
    let labels = menu(&ws, cx);
    assert!(
        labels.contains(&t!("shelf.copy_here").into_owned()),
        "{labels:?}"
    );
    assert!(
        labels.contains(&t!("shelf.lock").into_owned()),
        "{labels:?}"
    );
}

/// A check that lands after Escape belongs to no dialog: the shelf stays sealed.
#[gpui::test]
fn a_password_check_that_lands_after_escape_unlocks_nothing(cx: &mut TestAppContext) {
    let (ws, _view, _fs, _shell, cx) = sealed(cx);
    pick(&ws, cx, t!("shelf.unlock").into_owned());
    let open = wait_dialog(&ws, cx, true).expect("the dialog opens");

    // Submitted and cancelled in one turn, before the thread's answer can be looked at.
    open.update(cx, |dialog, cx| {
        dialog.type_for_test("hunter2", cx);
        dialog.submit_for_test(cx);
    });
    cx.dispatch_action(crate::shelf_lock::ShelfLockCancel);
    wait_dialog(&ws, cx, false);
    // Give the answer time to land: it must be dropped.
    for _ in 0..40 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(locked(cx), "the late answer must not open the shelf");
    assert!(dialog(&ws, cx).is_none());
    assert_eq!(menu(&ws, cx), [t!("shelf.unlock").into_owned()]);
}

/// Setting a password seals the shelf at once; the file a restart reads takes only the new one
/// after a change; "Lock now" seals it again; removing the password keeps the items.
#[gpui::test]
fn setting_changing_and_removing_the_password(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![file("a.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\s");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\s"));
    start(cx, &[(r"C:\s\a.txt", false)], None);
    assert!(!locked(cx));
    assert!(lock_config(cx).is_none(), "an old file has no password");

    // Two different entries lock nothing and say so.
    pick(&ws, cx, t!("shelf.lock_setup").into_owned());
    let open = wait_dialog(&ws, cx, true).expect("the dialog opens");
    open.update(cx, |dialog, cx| {
        dialog.type_for_test("hunter2", cx);
        dialog.type_confirm_for_test("hunter3", cx);
        dialog.submit_for_test(cx);
    });
    assert!(open.update(cx, |dialog, _| dialog.mismatch_for_test()));
    assert!(!locked(cx));
    assert!(lock_config(cx).is_none());

    // Matching ones lock it at once, and the hash is the one saved.
    enter(&open, cx, "hunter2");
    wait_dialog(&ws, cx, false);
    assert!(locked(cx));
    let config = lock_config(cx).expect("the password is saved");
    assert!(verify_lock(&config, "hunter2"));
    assert!(!verify_lock(&config, "hunter3"));

    // "Lock now" after unlocking seals it again without a restart.
    pick(&ws, cx, t!("shelf.unlock").into_owned());
    let open = wait_dialog(&ws, cx, true).expect("the dialog opens");
    enter(&open, cx, "hunter2");
    wait_dialog(&ws, cx, false);
    assert!(!locked(cx));
    pick(&ws, cx, t!("shelf.lock").into_owned());
    assert!(locked(cx));

    // Change: the shelf stays open here, and the file a restart reads takes only the new one.
    pick(&ws, cx, t!("shelf.unlock").into_owned());
    let open = wait_dialog(&ws, cx, true).expect("the dialog opens");
    enter(&open, cx, "hunter2");
    wait_dialog(&ws, cx, false);
    pick(&ws, cx, t!("shelf.change_password").into_owned());
    let open = wait_dialog(&ws, cx, true).expect("the dialog opens");
    enter(&open, cx, "next-one");
    wait_dialog(&ws, cx, false);
    assert!(!locked(cx), "changing keeps the shelf open here");
    assert!(verify_lock(&lock_config(cx).unwrap(), "next-one"));
    let bytes = cx.update(|_, cx| ShelfStore::global(cx).read(cx).bytes_for_test());
    let tmp_dir = tempfile::tempdir().unwrap();
    let file = tmp_dir.path().join("shelf.json");
    std::fs::write(&file, bytes).unwrap();
    let saved = crate::shelf::load(&file).unwrap();
    let saved = saved.lock.expect("the file holds the password");
    assert!(verify_lock(&saved, "next-one"));
    assert!(!verify_lock(&saved, "hunter2"), "the old one stops working");

    // Removed: the items stay, the shelf stays open, and the next start has no password.
    pick(&ws, cx, t!("shelf.remove_password").into_owned());
    let open = wait_dialog(&ws, cx, true).expect("the dialog opens");
    open.update(cx, ShelfLockDialog::submit_for_test);
    wait_dialog(&ws, cx, false);
    assert!(lock_config(cx).is_none());
    assert!(!locked(cx));
    assert_eq!(items_on_shelf(cx), 1);
    assert!(menu(&ws, cx).contains(&t!("shelf.lock_setup").into_owned()));
}

/// "Forgot password?" warns, then clears the items and the password, leaving an empty unlocked
/// shelf; the files the items pointed to are untouched.
#[gpui::test]
fn forgetting_the_password_clears_the_shelf_and_keeps_the_files(cx: &mut TestAppContext) {
    let (ws, _view, fs, _shell, cx) = sealed(cx);
    open_shelf(&ws, cx);
    let at = cx
        .debug_bounds("shelf-forgot-password")
        .expect("the link is drawn")
        .center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let open = wait_dialog(&ws, cx, true).expect("the reset asks first");
    // Nothing has happened yet: it waits for the confirmation.
    assert_eq!(items_on_shelf(cx), 2);
    assert!(locked(cx));

    open.update(cx, ShelfLockDialog::submit_for_test);
    wait_dialog(&ws, cx, false);
    assert!(lock_config(cx).is_none());
    assert!(!locked(cx));
    assert_eq!(items_on_shelf(cx), 0);
    assert_eq!(on_the_disk(&fs, Path::new(r"C:\s")), ["a.txt", "b.txt"]);
    refresh(cx);
    assert!(cx.debug_bounds("shelf-locked").is_none());
}
