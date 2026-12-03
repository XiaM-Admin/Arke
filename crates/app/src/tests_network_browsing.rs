//! Deterministic publication gates for list-focused typing during network refresh. No real share.

use super::*;
use arke_core::net::{FailKind, NetProbe, Reach};
use arke_core::network_cache::NetworkCache;
use arke_core::service::CacheDisposition;
use arke_core::{IoEvent, ListTiming};
use gpui::{AppContext as _, Focusable as _, Modifiers, MouseButton, point, px};

const ROOT: &str = r"\\snapshot-test\share\numbers";

fn mixed_entries() -> Vec<Entry> {
    let mut entries: Vec<_> = (0..6997)
        .map(|i| {
            if i % 2 == 0 {
                dir(&format!("{}", 10000 + i))
            } else {
                file(&format!("notes-{i:05}.txt"), 1)
            }
        })
        .collect();
    entries.extend([dir("30267"), dir("30268"), dir("30272"), dir("30276")]);
    assert_eq!(entries.len(), 7001);
    entries
}

/// Parking the worker makes snapshot arrival deterministic through the normal event handler.
struct SnapshotGate(Arc<FakeFs>);

impl SnapshotGate {
    fn new(path: &str) -> Self {
        let fs = FakeFs::new();
        fs.insert_dir(path, Vec::new());
        fs.hang(path);
        Self(fs)
    }
}

impl Drop for SnapshotGate {
    fn drop(&mut self) {
        self.0.release_all();
    }
}

fn snapshot(
    view: &Entity<Explorer>,
    cx: &mut VisualTestContext,
    mut entries: Vec<Entry>,
    cached: bool,
    complete: bool,
) {
    view.update(cx, |v, cx| {
        let sorted_by = v.list_sort();
        sorted_by.sort(&mut entries);
        v.handle_io_for_test(
            IoEvent::Listing {
                generation: v.listing_generation_for_test(),
                path: v.display_path().unwrap().to_path_buf(),
                entries: Arc::new(entries),
                sorted_by,
                complete,
                hidden_count: 0,
                timing: ListTiming::default(),
                cached,
            },
            cx,
        );
    });
    cx.run_until_parked();
}

fn pending(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> bool {
    view.update(cx, |v, _| v.has_pending_typeahead_for_test())
}

fn chosen(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Option<String> {
    view.update(cx, |v, _| selected_name(v))
}

fn focus_list(view: &Entity<Explorer>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |v, cx| window.focus(&v.focus_handle(cx), cx));
    });
    cx.run_until_parked();
}

#[gpui::test]
fn network_typing_before_first_model_selects_in_partial_7001(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    cx.run_until_parked();
    assert!(view.update(cx, |v, _| v.model.is_none()));
    cx.simulate_keystrokes("3 0 2 7 2");
    assert!(pending(&view, cx));
    snapshot(&view, cx, mixed_entries(), false, false);
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    assert!(!pending(&view, cx));
    assert!(!view.update(cx, |v, _| v.model.as_ref().unwrap().complete));
    assert!(view.update(cx, |v, _| v.list_scroll_for_test().y) < px(0.));
    snapshot(&view, cx, mixed_entries(), false, true);
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
}

#[gpui::test]
fn network_typing_later_batch_outlives_grouping_and_uses_name_anchor(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    snapshot(&view, cx, vec![dir("30267"), dir("30268")], false, false);
    // An expired grouping clock must not expire unresolved input.
    view.update(cx, |v, cx| {
        v.type_at_for_test(
            "30272",
            Instant::now().checked_sub(Duration::from_secs(2)).unwrap(),
            cx,
        );
    });
    snapshot(&view, cx, mixed_entries(), false, false);
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));

    view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::New, cx));
    snapshot(
        &view,
        cx,
        vec![file("a", 0), file("c", 0), file("m", 0)],
        false,
        false,
    );
    cx.simulate_keystrokes("end b");
    assert!(pending(&view, cx));
    snapshot(
        &view,
        cx,
        vec![
            file("a", 0),
            file("b1", 0),
            file("b2", 0),
            file("c", 0),
            file("m", 0),
        ],
        false,
        false,
    );
    assert_eq!(
        chosen(&view, cx).as_deref(),
        Some("b1"),
        "anchor m moved from index 2 to 4"
    );
}

#[gpui::test]
fn network_typing_never_matches_old_folder_during_navigation(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    gate.0.insert_dir(r"C:\old", vec![dir("30272")]);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), r"C:\old");
    wait_until(cx, &view, "old folder", loaded(r"C:\old"));
    view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::New, cx));
    cx.simulate_keystrokes("3 0 2 7 2");
    assert_eq!(chosen(&view, cx), None);
    assert!(pending(&view, cx));
    snapshot(&view, cx, vec![dir("30272")], false, false);
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    assert_eq!(
        view.update(cx, |v, _| v.current_path().unwrap().to_path_buf()),
        PathBuf::from(ROOT)
    );
}

#[gpui::test]
fn network_cached_typing_is_early_and_fresh_selection_follows_names(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    snapshot(&view, cx, mixed_entries(), true, false);
    cx.simulate_keystrokes("3 0 2 7 2");
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    assert!(view.update(cx, |v, cx| {
        v.info_parts(cx)
            .contains(&t!("info.cached_refreshing").into_owned())
    }));
    let old_index = view.update(cx, |v, _| v.cursor);
    let mut fresh = mixed_entries();
    fresh.push(dir("00000"));
    snapshot(&view, cx, fresh, false, true);
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    assert_ne!(view.update(cx, |v, _| v.cursor), old_index);
    assert!(!view.update(cx, |v, _| v.showing_cached));

    view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::Refresh, cx));
    snapshot(&view, cx, mixed_entries(), true, false);
    let without = mixed_entries()
        .into_iter()
        .filter(|e| &*e.name != "30272")
        .collect();
    snapshot(&view, cx, without, false, true);
    assert!(view.update(cx, |v, _| v.selection.is_empty()));
}

#[gpui::test]
fn network_new_target_waits_for_final_and_no_match_or_error_ends_intent(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    let cached = mixed_entries()
        .into_iter()
        .filter(|e| &*e.name != "30272")
        .collect();
    snapshot(&view, cx, cached, true, false);
    cx.simulate_keystrokes("3 0 2 7 2");
    assert!(pending(&view, cx));
    assert_ne!(chosen(&view, cx).as_deref(), Some("30272"));
    snapshot(&view, cx, mixed_entries(), false, true);
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    assert!(!pending(&view, cx));

    for fail in [false, true] {
        view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::New, cx));
        snapshot(&view, cx, Vec::new(), false, false);
        cx.simulate_keystrokes("3 0 2 7 2");
        assert!(pending(&view, cx));
        if fail {
            view.update(cx, |v, cx| {
                v.handle_io_for_test(
                    IoEvent::ListFailed {
                        generation: v.listing_generation_for_test(),
                        path: ROOT.into(),
                        error: "interrupted enumeration".into(),
                        kind: FailKind::Other,
                        cache: CacheDisposition::Retain,
                    },
                    cx,
                );
            });
        } else {
            snapshot(&view, cx, Vec::new(), false, true);
        }
        assert!(!pending(&view, cx));
        snapshot(&view, cx, vec![dir("30272")], false, true);
        assert_eq!(chosen(&view, cx), None);
    }
}

#[gpui::test]
fn network_pending_typing_is_cancelled_even_when_actions_select_nothing(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    for key in [
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "pageup",
        "pagedown",
        "shift-down",
        "escape",
        "f2",
        "ctrl-f",
        "ctrl-l",
        "f5",
    ] {
        view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::New, cx));
        snapshot(&view, cx, Vec::new(), false, false);
        focus_list(&view, cx);
        cx.simulate_keystrokes("3 0 2 7 2");
        assert!(pending(&view, cx), "before {key}");
        cx.simulate_keystrokes(key);
        assert!(
            !pending(&view, cx),
            "{key} must cancel with no row selected"
        );
        snapshot(&view, cx, vec![dir("30272")], false, true);
        assert_eq!(
            chosen(&view, cx),
            None,
            "{key} must not be undone by a snapshot"
        );
    }
}

#[gpui::test]
fn network_pending_typing_mouse_external_selection_and_new_prefix_win(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    for on_row in [false, true] {
        view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::New, cx));
        snapshot(&view, cx, vec![dir("alpha")], false, false);
        focus_list(&view, cx);
        cx.simulate_keystrokes("3 0 2 7 2");
        let at = view.update(cx, |v, _| {
            let bounds = v.list_bounds_for_test();
            point(
                bounds.left() + px(100.),
                if on_row {
                    bounds.top() + v.row_height() * 0.5
                } else {
                    bounds.bottom() - px(30.)
                },
            )
        });
        // Cancels on press, before a marquee could start or a row click could finish.
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        assert!(!pending(&view, cx));
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        snapshot(&view, cx, vec![dir("alpha"), dir("30272")], false, true);
        assert_ne!(chosen(&view, cx).as_deref(), Some("30272"));
    }
    view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::New, cx));
    snapshot(&view, cx, vec![dir("alpha")], false, false);
    focus_list(&view, cx);
    cx.simulate_keystrokes("3 0 2 7 2");
    view.update(cx, |v, cx| {
        v.select_in_folder(Path::new(ROOT), vec![Arc::from("alpha")], cx);
    });
    assert!(!pending(&view, cx));
    snapshot(&view, cx, vec![dir("alpha"), dir("30272")], false, true);
    assert_eq!(chosen(&view, cx).as_deref(), Some("alpha"));

    view.update(cx, |v, cx| v.navigate(ROOT.into(), NavKind::New, cx));
    snapshot(&view, cx, vec![dir("alpha")], false, false);
    view.update(cx, |v, cx| {
        v.type_at_for_test(
            "30272",
            Instant::now().checked_sub(Duration::from_secs(2)).unwrap(),
            cx,
        );
    });
    cx.simulate_keystrokes("a");
    assert_eq!(chosen(&view, cx).as_deref(), Some("alpha"));
    assert!(!pending(&view, cx));
    snapshot(&view, cx, vec![dir("alpha"), dir("30272")], false, true);
    assert_eq!(chosen(&view, cx).as_deref(), Some("alpha"));
}

#[gpui::test]
fn network_keyboard_menu_cancels_pending_typing(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    snapshot(&view, cx, vec![dir("alpha")], false, false);
    cx.simulate_keystrokes("down 3 0 2 7 2");
    assert!(pending(&view, cx));
    cx.simulate_keystrokes("shift-f10");
    assert!(!pending(&view, cx));
    snapshot(&view, cx, vec![dir("alpha"), dir("30272")], false, true);
    assert_eq!(chosen(&view, cx).as_deref(), Some("alpha"));
    cx.simulate_keystrokes("escape");
}

#[gpui::test]
fn network_paste_start_and_completion_cancel_pending_typing(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let shell = Arc::new(FakeShell::default());
    *shell.clipboard.lock() = Some((
        ClipboardFiles {
            paths: vec![PathBuf::from(r"C:\source\pasted.txt")],
            cut: false,
        },
        1,
    ));
    let (release, blocked) = flume::bounded::<()>(1);
    *shell.on_op.lock() = Some(Box::new(move |_| {
        let _ = blocked.recv();
    }));
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::clone(&shell), ROOT);
    snapshot(
        &view,
        cx,
        vec![dir("alpha"), file("pasted.txt", 1)],
        false,
        false,
    );
    cx.simulate_keystrokes("3 0 2 7 2");
    assert!(pending(&view, cx));
    cx.simulate_keystrokes("ctrl-v");
    assert!(!pending(&view, cx));
    wait_until(cx, &view, "paste blocked before completion", |v| {
        v.ops_running > 0 && !shell.ops().is_empty()
    });
    cx.simulate_keystrokes("3 0 2 7 2");
    assert!(pending(&view, cx));
    release.send(()).unwrap();
    wait_until(cx, &view, "paste selects its result", |v| {
        v.ops_running == 0 && v.selection.contains("pasted.txt")
    });
    assert!(!pending(&view, cx));
    snapshot(
        &view,
        cx,
        vec![dir("alpha"), dir("30272"), file("pasted.txt", 1)],
        false,
        true,
    );
    assert_eq!(chosen(&view, cx).as_deref(), Some("pasted.txt"));
}

#[gpui::test]
fn network_quick_look_step_cancels_pending_typing(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    gate.0
        .set_content(Path::new(ROOT).join("a.txt"), b"a".to_vec());
    gate.0
        .set_content(Path::new(ROOT).join("b.txt"), b"b".to_vec());
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    snapshot(
        &view,
        cx,
        vec![file("a.txt", 1), file("b.txt", 1)],
        false,
        false,
    );
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "quick look ready", |v| v.preview.is_some());
    view.update(cx, |v, cx| v.type_at_for_test("30272", Instant::now(), cx));
    assert!(pending(&view, cx));
    cx.run_until_parked();
    let bounds = cx.debug_bounds("ql-next-item").unwrap();
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!pending(&view, cx));
    assert_eq!(chosen(&view, cx).as_deref(), Some("b.txt"));
    snapshot(
        &view,
        cx,
        vec![dir("30272"), file("a.txt", 1), file("b.txt", 1)],
        false,
        true,
    );
    assert_eq!(chosen(&view, cx).as_deref(), Some("b.txt"));
}

#[gpui::test]
fn network_automatic_rescan_transfers_intent_but_navigation_does_not(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    gate.0.insert_dir(r"C:\next", Vec::new());
    gate.0.hang(r"C:\next");
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    snapshot(&view, cx, Vec::new(), false, false);
    cx.simulate_keystrokes("3 0 2 7 2");
    let previous = view.update(cx, |v, cx| {
        let generation = v.listing_generation_for_test();
        v.handle_io_for_test(IoEvent::NeedsRescan { generation }, cx);
        generation
    });
    assert!(pending(&view, cx));
    assert_ne!(
        previous,
        view.update(cx, |v, _| v.listing_generation_for_test())
    );
    snapshot(&view, cx, vec![dir("30272")], false, false);
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    cx.simulate_keystrokes("9");
    assert!(pending(&view, cx));
    view.update(cx, |v, cx| v.navigate(r"C:\next".into(), NavKind::New, cx));
    snapshot(&view, cx, vec![dir("302729")], false, true);
    assert_eq!(chosen(&view, cx), None);
}

#[gpui::test]
fn network_cache_failure_labels_and_discard_are_target_specific(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    gate.0
        .insert_dir(r"\\snapshot-test\share\other", Vec::new());
    gate.0.hang(r"\\snapshot-test\share\other");
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    snapshot(&view, cx, vec![dir("30272")], true, false);
    cx.simulate_keystrokes("3 0 2 7 2");
    view.update(cx, |v, cx| {
        v.handle_io_for_test(
            IoEvent::ListFailed {
                generation: v.listing_generation_for_test(),
                path: ROOT.into(),
                error: "refresh failed".into(),
                kind: FailKind::Other,
                cache: CacheDisposition::Retain,
            },
            cx,
        );
        assert!(v.showing_cached);
        assert!(
            v.info_parts(cx)
                .contains(&t!("info.cached_refresh_failed").into_owned())
        );
        assert!(
            !v.info_parts(cx)
                .contains(&t!("info.cached_offline").into_owned())
        );
        v.handle_io_for_test(
            IoEvent::ListFailed {
                generation: v.listing_generation_for_test(),
                path: ROOT.into(),
                error: "offline".into(),
                kind: FailKind::Offline,
                cache: CacheDisposition::Retain,
            },
            cx,
        );
        assert!(
            v.info_parts(cx)
                .contains(&t!("info.cached_offline").into_owned())
        );
        v.navigate(r"\\snapshot-test\share\other".into(), NavKind::New, cx);
        v.handle_io_for_test(
            IoEvent::ListFailed {
                generation: v.listing_generation_for_test(),
                path: r"\\snapshot-test\share\other".into(),
                error: "access denied".into(),
                kind: FailKind::NeedsLogin,
                cache: CacheDisposition::Discard,
            },
            cx,
        );
        assert_eq!(
            v.current_path(),
            Some(Path::new(ROOT)),
            "unrelated cached folder stays"
        );
    });
    snapshot(&view, cx, vec![dir("30272")], true, false);
    view.update(cx, |v, cx| {
        v.handle_io_for_test(
            IoEvent::ListFailed {
                generation: v.listing_generation_for_test(),
                path: ROOT.into(),
                error: "access denied".into(),
                kind: FailKind::NeedsLogin,
                cache: CacheDisposition::Discard,
            },
            cx,
        );
        assert!(v.model.is_none());
        assert!(v.selection.is_empty());
        assert_eq!(v.display_path(), Some(Path::new(ROOT)));
        assert!(v.failed.is_some());
        assert!(v.error_action.is_some());
        assert!(!v.showing_cached);
    });
}

#[gpui::test]
fn network_completed_typing_keeps_cycle_space_and_group_reveal(cx: &mut TestAppContext) {
    let gate = SnapshotGate::new(ROOT);
    let (view, cx) = setup(cx, Arc::clone(&gate.0), Arc::default(), ROOT);
    snapshot(
        &view,
        cx,
        vec![
            file("a note", 0),
            file("alpha", 0),
            file("beta", 0),
            file("bravo", 0),
        ],
        false,
        true,
    );
    view.update(cx, |v, cx| {
        v.group_rows = true;
        v.toggle_group(&gpui::SharedString::from("B"), cx);
    });
    cx.simulate_keystrokes("b");
    assert_eq!(chosen(&view, cx).as_deref(), Some("beta"));
    assert!(view.update(cx, |v, _| v.groups().unwrap().rows.iter().all(|row| !matches!(row, crate::explorer::groups::Row::Header { label, collapsed: true, .. } if label.as_ref() == "B"))));
    cx.simulate_keystrokes("b");
    assert_eq!(chosen(&view, cx).as_deref(), Some("bravo"));
    cx.simulate_keystrokes("b");
    assert_eq!(chosen(&view, cx).as_deref(), Some("beta"));
    cx.simulate_keystrokes("escape a space");
    assert_eq!(chosen(&view, cx).as_deref(), Some("a note"));
    assert!(!view.update(cx, |v, _| v.quick_look));
    cx.simulate_keystrokes("escape space");
    assert!(view.update(cx, |v, _| v.quick_look));
}

struct UpProbe;
impl NetProbe for UpProbe {
    fn unc(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
    fn reach(&self, _: &str) -> Reach {
        Reach::Up
    }
}

#[gpui::test]
fn network_reopened_disk_store_is_selectable_before_live_completion(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let store_path = temp.path().to_path_buf();
    // Seed and drain off the UI thread, then recreate the store with empty memory.
    let seeded_path = store_path.clone();
    std::thread::spawn(move || {
        let store = NetworkCache::new(Some(seeded_path));
        let key = arke_core::network_cache::key(Path::new(ROOT)).unwrap();
        store.put(&key, Arc::new(mixed_entries()), SystemTime::now(), || true);
        store.flush();
    })
    .join()
    .unwrap();
    let store = Arc::new(NetworkCache::new(Some(store_path)));
    let drain = Arc::clone(&store);
    let gate = SnapshotGate::new(ROOT);
    let mut fresh = mixed_entries();
    fresh.push(dir("30299"));
    gate.0.insert_dir(ROOT, fresh);
    let shell = Arc::new(FakeShell::default());
    *shell.net_probe.lock() = Some(Arc::new(UpProbe));
    init_test_app(cx);
    cx.update(|cx| {
        crate::text_input::bind_keys(cx);
        crate::explorer::bind_keys(cx);
    });
    let services = Services {
        fs: Arc::clone(&gate.0) as Arc<dyn arke_core::Fs>,
        shell,
        remotes: crate::remote_shell::test_remotes(),
    };
    let (host, cx) = cx.add_window_view(move |window, cx| PaneHost {
        view: cx
            .new(|cx| Explorer::new_with_network_cache(services, ROOT.into(), store, window, cx)),
        title: crate::explorer::TitleLayout::default(),
    });
    let view = host.read_with(cx, |host, _| host.view.clone());
    wait_until(cx, &view, "restart cache before live listing", |v| {
        v.showing_cached
    });
    cx.simulate_keystrokes("3 0 2 7 2");
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    assert!(!view.update(cx, |v, _| v.model.as_ref().unwrap().complete));
    assert!(view.update(cx, |v, _| v.list_scroll_for_test().y) < px(0.));
    gate.0.release_all();
    wait_until(cx, &view, "fresh completion", loaded(ROOT));
    assert!(!view.update(cx, |v, _| v.showing_cached));
    assert_eq!(chosen(&view, cx).as_deref(), Some("30272"));
    assert!(view.update(cx, |v, _| names(v).contains(&"30299".into())));
    // Live publication precedes admission. Wait for that admission, then drain the test-owned
    // writer before its temporary directory is removed; never flush from production UI code.
    std::thread::spawn(move || {
        let key = arke_core::network_cache::key(Path::new(ROOT)).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !drain
            .get(&key)
            .is_some_and(|entries| entries.iter().any(|e| &*e.name == "30299"))
        {
            assert!(Instant::now() < until, "fresh snapshot was not admitted");
            std::thread::yield_now();
        }
        drain.flush();
    })
    .join()
    .unwrap();
}
