//! GPUI tests for "This PC" search answered by voidtools Everything (`global_search`,
//! `everything_query`, `explorer_scope`): a scripted client (`everything::fake`) stands in for the
//! PC's Everything, so these run where none is installed. What the user sees is checked here — the
//! results, the status line, the placeholders and the panel controls.

use super::*;
use crate::everything::EverythingItem;
use crate::everything::EverythingVariant::{V14, V15a};
use crate::everything::LaunchError;
use crate::everything::fake::FakeEverything;
use crate::explorer::scope::ComputerNotice;
use crate::explorer::scope::Scope;
use crate::global_search::{EverythingState, GlobalSearch, Roots};
use crate::settings::{Settings, SettingsStore};
use gpui::AppContext as _;

/// One item as Everything's IPC reply describes it (`attributes` is Windows' file attributes).
fn item(path: &str, is_dir: bool, attributes: u32) -> EverythingItem {
    EverythingItem {
        path: PathBuf::from(path),
        is_dir,
        size: if is_dir { 0 } else { 16 },
        modified: None,
        attributes,
    }
}

fn everything_file(path: &str) -> EverythingItem {
    item(path, false, 0)
}

fn everything_dir(path: &str) -> EverythingItem {
    item(path, true, 0)
}

/// A hidden file: `FILE_ATTRIBUTE_HIDDEN`, which Everything reports and Arke skips unless hidden
/// items are shown (they aren't, in whole-PC search).
fn hidden_file(path: &str) -> EverythingItem {
    item(path, false, 0x2)
}

/// An Explorer on a fake `C:\t`, with `fake` answering "this PC" search: the app's own setup,
/// except that the Everything client is a script (`Roots::Fixed`, so nothing reaches the PC).
/// `settings` changes the settings first, as a stored settings.json would.
fn everything_search_with(
    cx: &mut TestAppContext,
    settings: impl FnOnce(&mut Settings),
    fake: FakeEverything,
) -> (
    Entity<Workspace>,
    Entity<Explorer>,
    Entity<GlobalSearch>,
    Arc<FakeEverything>,
    &mut VisualTestContext,
) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\t", vec![]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), r"C:\t");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\t"));
    let fake = Arc::new(fake);
    let global = cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(settings, cx));
        GlobalSearch::init_with_backend(
            fs as Arc<dyn arke_core::Fs>,
            shell as Arc<dyn Shell>,
            Roots::Fixed(vec![PathBuf::from(r"C:\")]),
            None,
            Arc::clone(&fake) as Arc<dyn crate::everything::Backend>,
            cx,
        )
    });
    (ws, view, global, fake, cx)
}

/// [`everything_search_with`] with the settings as they ship (`global_search` off,
/// `search_use_everything` on).
fn everything_search(
    cx: &mut TestAppContext,
    fake: FakeEverything,
) -> (
    Entity<Workspace>,
    Entity<Explorer>,
    Entity<GlobalSearch>,
    Arc<FakeEverything>,
    &mut VisualTestContext,
) {
    everything_search_with(cx, |_| {}, fake)
}

/// What `GlobalSearch` says Everything is doing.
fn everything_state(cx: &VisualTestContext, global: &Entity<GlobalSearch>) -> EverythingState {
    cx.read_entity(global, |g, _| g.everything_state())
}

/// Waits for the scripted client's answer to reach `GlobalSearch`: probes, starts and the
/// database poller run on threads of their own.
fn wait_for_state(
    cx: &mut VisualTestContext,
    global: &Entity<GlobalSearch>,
    what: &str,
    pred: impl Fn(EverythingState) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if pred(everything_state(cx, global)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Handles the reports the Everything threads sent that the UI thread hasn't picked up yet.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Switches the search box to "This PC", with the cursor still in it.
fn search_computer(cx: &mut VisualTestContext, view: &Entity<Explorer>) {
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_scope(Scope::Computer, cx);
            v.keep_filter_focus(window, cx);
        });
    });
    cx.run_until_parked();
}

/// Waits until "this PC" offers at least `at_least` panel controls (the built-in index's rebuild
/// button, the background service).
fn wait_for_controls(cx: &mut VisualTestContext, view: &Entity<Explorer>, at_least: usize) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if view.update(cx, |_, cx| Explorer::index_controls_for_test(cx)) >= at_least {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {at_least} index controls"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What the context bar says, left to right.
fn info_parts(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |v, cx| v.info_parts(cx))
}

/// AC1: `global_search` off, `search_use_everything` on, an Everything client answering — "this
/// PC" lists its results at once (no `scope.computer_off` gate) and Arke starts no index of its
/// own.
#[gpui::test]
fn everything_answers_whole_pc_search_without_the_index_setting(cx: &mut TestAppContext) {
    let hit = r"C:\tools\report.txt";
    let (_, view, global, fake, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14])
            .live(V14, true)
            .answers(vec![everything_file(hit)]),
    );
    wait_for_state(cx, &global, "Everything ready", |state| {
        state == EverythingState::Ready
    });
    // The settings' own state: Everything answers although Arke's index is off.
    cx.update(|_, cx| {
        let settings = SettingsStore::global(cx).read(cx).settings.clone();
        assert!(!settings.global_search, "Arke's own index is off");
        assert!(settings.search_use_everything, "Everything is preferred");
    });
    assert!(cx.read_entity(&global, |g, _| g.enabled() && g.using_everything()));
    assert!(
        cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()),
        "no IndexService is built while Everything answers"
    );
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    // No "whole-PC search is off" gate: the prompt shows, as with an index that is on.
    view.update(cx, |v, cx| {
        assert_eq!(
            v.computer_notice_for_test(cx),
            Some(ComputerNotice::Prompt),
            "the prompt, not scope.computer_off"
        );
    });
    cx.simulate_input("report");
    wait_until(cx, &view, "the Everything hit", |v| final_hits(v) == [hit]);
    view.update(cx, |v, cx| assert_eq!(v.computer_notice_for_test(cx), None));
    assert!(
        cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()),
        "still no index of Arke's own"
    );
    assert!(!fake.queries().is_empty(), "Everything answered the query");
}

/// AC2 smoke: files and folders come back with their whole paths, from the text as typed (the
/// translation that reaches Everything is what the client logged).
#[gpui::test]
fn everything_lists_files_and_folders_with_their_whole_paths(cx: &mut TestAppContext) {
    let file = r"C:\tools\report.txt";
    let folder = r"C:\docs\report";
    let (_, view, global, fake, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14])
            .live(V14, true)
            .answers(vec![everything_file(file), everything_dir(folder)]),
    );
    wait_for_state(cx, &global, "Everything ready", |state| {
        state == EverythingState::Ready
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    cx.simulate_input("report");
    wait_until(cx, &view, "both hits", |v| final_hits(v).len() == 2);
    let mut hits = view.update(cx, |v, _| final_hits(v));
    hits.sort();
    assert_eq!(hits, [r"C:\docs\report", r"C:\tools\report.txt"]);
    let queries = fake.queries();
    assert!(
        queries.last().is_some_and(|q| q.query.contains("report")),
        "the typed text reached Everything: {queries:?}"
    );
}

/// The whole-PC page's Location cell cuts long folders at the start; resting the mouse on it
/// shows the hit's whole path in the standard tooltip.
#[gpui::test]
fn hovering_a_whole_pc_result_location_shows_its_whole_path(cx: &mut TestAppContext) {
    let hit = r"C:\tools\report.txt";
    let (_, view, global, _, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14])
            .live(V14, true)
            .answers(vec![everything_file(hit)]),
    );
    wait_for_state(cx, &global, "Everything ready", |state| {
        state == EverythingState::Ready
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    cx.simulate_input("report");
    wait_until(cx, &view, "the hit", |v| final_hits(v) == [hit]);
    let cell = cx
        .debug_bounds(r"location:C:\tools\report.txt")
        .expect("the hit's Location cell");
    let at = cell.center();
    cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    cx.run_until_parked();
    let card = cx
        .debug_bounds("tooltip-card")
        .expect("the whole path, on hover");
    assert!(
        card.bottom() < at.y,
        "above the pointer: {card:?} at {at:?}"
    );
}

/// AC3: a service is installed and no client runs — the first search starts it once, silently,
/// and the query waits for it: the state change re-runs it, so the results come without retyping.
#[gpui::test]
fn a_search_starts_everything_once_and_its_results_follow(cx: &mut TestAppContext) {
    let hit = r"C:\tools\report.txt";
    let (_, view, global, fake, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14]).answers(vec![everything_file(hit)]),
    );
    wait_for_state(cx, &global, "installed but not running", |state| {
        state == EverythingState::InstalledOffline
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    cx.simulate_input("report");
    wait_for_state(cx, &global, "Everything started", |state| {
        state == EverythingState::Ready
    });
    wait_until(cx, &view, "the hit", |v| final_hits(v) == [hit]);
    assert_eq!(fake.launched(), [V14], "started once, silently");
    // Asking again uses the client that is up: nothing is started a second time.
    let asked = fake.queries().len();
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("report");
    wait_until(cx, &view, "the hit again", |v| {
        final_hits(v) == [hit] && !v.search_results.as_ref().is_some_and(|r| r.searching)
    });
    wait_until(cx, &view, "the second query", |_| {
        fake.queries().len() > asked
    });
    assert_eq!(fake.launched(), [V14], "not started again");
}

/// Readiness: while Everything loads its database nothing answers yet — the status says so — and
/// the query runs as soon as the poller sees it loaded, without the user typing again.
#[gpui::test]
fn the_loading_status_shows_then_results_follow_without_retyping(cx: &mut TestAppContext) {
    let hit = r"C:\tools\report.txt";
    let (_, view, global, fake, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14])
            // Still reading its volumes when Arke looks first, loaded when the poller looks.
            .next_probe(V14, false)
            .next_probe(V14, true)
            .answers(vec![everything_file(hit)]),
    );
    wait_for_state(cx, &global, "the database loading", |state| {
        state == EverythingState::LoadingDb
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    let loading = t!("search.everything_loading").into_owned();
    assert!(
        info_parts(&view, cx).contains(&loading),
        "the bar says Everything is loading its index"
    );
    // One letter, so the loading window isn't spent typing: nothing is asked, and the list says
    // the answer is still coming.
    cx.simulate_input("r");
    view.update(cx, |v, _| assert!(v.search_results.is_none()));
    view.update(cx, |v, cx| assert!(v.shows_building_state(cx)));
    view.update(cx, |v, cx| {
        assert_eq!(
            v.computer_notice_for_test(cx),
            Some(ComputerNotice::Building)
        );
    });
    assert!(fake.queries().is_empty(), "nothing is asked while it loads");
    // The poller finds the database loaded: the query typed meanwhile runs now.
    wait_for_state(cx, &global, "the database loaded", |state| {
        state == EverythingState::Ready
    });
    wait_until(cx, &view, "the hit", |v| final_hits(v) == [hit]);
    assert!(!fake.queries().is_empty(), "the pending query ran");
}

/// AC4: `search_use_everything` off in settings — this PC is never asked about Everything, and
/// whole-PC search stays off with `global_search` off too.
#[gpui::test]
fn without_the_setting_everything_is_never_asked(cx: &mut TestAppContext) {
    let hit = r"C:\tools\report.txt";
    let (_, view, global, fake, cx) = everything_search_with(
        cx,
        |settings| settings.search_use_everything = false,
        FakeEverything::new(&[V14])
            .live(V14, true)
            .answers(vec![everything_file(hit)]),
    );
    settle(cx);
    assert_eq!(fake.probes(), 0, "this PC is never asked");
    assert_eq!(everything_state(cx, &global), EverythingState::Unavailable);
    assert!(!cx.read_entity(&global, |g, _| g.enabled()));
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    view.update(cx, |v, cx| {
        assert_eq!(v.computer_notice_for_test(cx), Some(ComputerNotice::Off));
    });
    cx.simulate_input("report");
    settle(cx);
    assert!(fake.queries().is_empty(), "nothing is asked of Everything");
    assert!(view.update(cx, |v, _| final_hits(v).is_empty()));
    view.update(cx, |v, cx| {
        assert_eq!(
            v.computer_notice_for_test(cx),
            Some(ComputerNotice::Off),
            "scope.computer_off with global_search off as well"
        );
    });
}

/// AC4: a start that fails tries the other installed version once, gives up into the cooldown,
/// and then shows the off state — no third start, however much is typed.
#[gpui::test]
fn a_failed_start_tries_both_versions_once_and_then_stays_off(cx: &mut TestAppContext) {
    let (_, view, global, fake, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14, V15a]).launch_fails(LaunchError::Spawn(5)),
    );
    wait_for_state(cx, &global, "installed but not running", |state| {
        state == EverythingState::InstalledOffline
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    cx.simulate_input("report");
    wait_for_state(cx, &global, "the cooldown", |state| {
        state == EverythingState::FailedCooldown
    });
    assert_eq!(fake.launched(), [V14, V15a], "each version once");
    view.update(cx, |v, cx| {
        assert_eq!(v.computer_notice_for_test(cx), Some(ComputerNotice::Off));
    });
    // Inside the cooldown nothing is started again (global_search is off, so nothing answers).
    let launched = fake.launched();
    cx.simulate_input("x");
    settle(cx);
    assert_eq!(fake.launched(), launched, "no third start inside it");
    assert!(view.update(cx, |v, _| final_hits(v).is_empty()));
    view.update(cx, |v, cx| {
        assert_eq!(v.computer_notice_for_test(cx), Some(ComputerNotice::Off));
    });
}

/// AC5 smoke: what Everything returns goes through Arke's exclusions before it is listed — the
/// recycle bin, build folders (with "skip build folders" on) and hidden items are dropped — and
/// `content:` stays unavailable here.
#[gpui::test]
fn only_the_items_arke_would_list_come_from_everything(cx: &mut TestAppContext) {
    let kept = r"C:\tools\report.txt";
    let (_, view, global, fake, cx) = everything_search_with(
        cx,
        |settings| settings.search_skip_build_dirs = true,
        FakeEverything::new(&[V14]).live(V14, true).answers(vec![
            everything_file(r"C:\$RECYCLE.BIN\S-1-5\deleted.txt"),
            everything_file(r"C:\tools\node_modules\pkg\index.js"),
            hidden_file(r"C:\tools\secret.txt"),
            everything_file(kept),
        ]),
    );
    wait_for_state(cx, &global, "Everything ready", |state| {
        state == EverythingState::Ready
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    // One letter every scripted name has: the exclusions decide what is listed, not the text.
    cx.simulate_input("e");
    wait_until(cx, &view, "the one item Arke lists", |v| {
        final_hits(v) == [kept]
    });
    settle(cx);
    assert_eq!(view.update(cx, |v, _| final_hits(v)), [kept]);
    // `content:` can't be searched for the whole PC: nothing is asked of Everything, and the list
    // says why instead of "no match".
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("content:foo");
    settle(cx);
    view.update(cx, |v, cx| {
        assert_eq!(
            v.computer_notice_for_test(cx),
            Some(ComputerNotice::Contents),
            "scope.contents_unavailable"
        );
    });
    assert!(view.update(cx, |v, _| final_hits(v).is_empty()));
    let asked = fake.queries().len();
    cx.simulate_input("o");
    settle(cx);
    let queries = fake.queries();
    assert_eq!(queries.len(), asked, "no query for `content:`");
    assert!(
        queries.iter().all(|q| !q.query.contains("foo")),
        "the content term never reached Everything: {queries:?}"
    );
}

/// R4/AC5: the bar says Everything answers instead of counting an index, an empty answer reads as
/// "no match" (not "still indexing"), and the `arke-indexd` service and rebuild controls are
/// hidden while Everything answers — they come back with Arke's own index.
#[gpui::test]
fn the_bar_names_everything_and_offers_no_index_controls(cx: &mut TestAppContext) {
    let hit = r"C:\tools\report.txt";
    let (_, view, global, fake, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14])
            .live(V14, true)
            .answers(vec![everything_file(hit)]),
    );
    wait_for_state(cx, &global, "Everything ready", |state| {
        state == EverythingState::Ready
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    cx.simulate_input("report");
    wait_until(cx, &view, "the hit", |v| final_hits(v) == [hit]);
    let ready = t!("search.everything_ready").into_owned();
    let incomplete = t!("scope.results_incomplete").into_owned();
    let parts = info_parts(&view, cx);
    assert!(parts.contains(&ready), "{parts:?}");
    assert!(!parts.contains(&incomplete), "{parts:?}");
    assert_eq!(
        view.update(cx, |_, cx| Explorer::index_controls_for_test(cx)),
        0,
        "no arke-indexd service, no rebuild button"
    );
    // Nothing matches: Everything answered, so it is "no match", not a build in progress.
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("zzz");
    wait_until(cx, &view, "the empty answer", |v| {
        v.search_results
            .as_ref()
            .is_some_and(|r| r.hits.is_empty() && !r.searching)
    });
    view.update(cx, |v, cx| {
        assert!(!v.shows_building_state(cx), "nothing is still coming");
        assert_eq!(
            v.computer_notice_for_test(cx),
            None,
            "the list says no match"
        );
    });
    let parts = info_parts(&view, cx);
    assert!(!parts.contains(&incomplete), "{parts:?}");
    assert!(parts.contains(&ready), "{parts:?}");
    // Arke's own index has those controls: taking Everything away brings them back.
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |settings| {
                    settings.search_use_everything = false;
                    settings.global_search = true;
                },
                cx,
            );
        });
    });
    wait_for_controls(cx, &view, 1);
    assert!(fake.queries().iter().all(|q| q.live.variant == V14));
}

/// R4/AC5: Settings › Search is usable without "Search this PC" while Everything answers: what
/// the section holds applies to Everything's results too, so the build-folder switch works —
/// until the Everything switch goes off, and then the section is covered like the rest.
#[gpui::test]
fn everything_makes_search_settings_usable_without_the_switch(cx: &mut TestAppContext) {
    let (ws, _view, global, _fake, cx) = everything_search(cx, FakeEverything::new(&[V14]));
    // Installed but not running: Everything is this PC's backend just the same.
    wait_for_state(cx, &global, "Everything installed", |state| {
        state == EverythingState::InstalledOffline
    });
    assert!(!settings(cx).global_search, "Arke's own index is off");
    assert!(cx.read_entity(&global, |g, _| g.using_everything()));
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    ws.update(cx, |ws, cx| {
        ws.settings_category_for_test(&t!("settings.search"), cx);
    });
    cx.run_until_parked();
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} should be drawn"));
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    };
    assert!(!settings(cx).search_skip_build_dirs, "off by default");
    click(cx, "search-skip-build");
    assert!(
        settings(cx).search_skip_build_dirs,
        "Everything drops build folders too, so the switch works without Arke's index"
    );
    // Everything turned off: nothing answers this PC, so the section is covered once more.
    click(cx, "search-use-everything");
    assert!(!settings(cx).search_use_everything);
    wait_for_state(cx, &global, "Everything off", |state| {
        state == EverythingState::Unavailable
    });
    settle(cx);
    assert!(!cx.read_entity(&global, |g, _| g.using_everything()));
    click(cx, "search-skip-build");
    assert!(
        settings(cx).search_skip_build_dirs,
        "covered once nothing answers this PC"
    );
}

/// AC4/R4: turning "prefer Everything" off while it answers sends the query back through the
/// now-off backend: the old results go, and further typing never reaches Everything again.
#[gpui::test]
fn turning_the_setting_off_stops_asking_everything(cx: &mut TestAppContext) {
    let hit = r"C:\tools\report.txt";
    let (_, view, global, fake, cx) = everything_search(
        cx,
        FakeEverything::new(&[V14])
            .live(V14, true)
            .answers(vec![everything_file(hit)]),
    );
    wait_for_state(cx, &global, "Everything ready", |state| {
        state == EverythingState::Ready
    });
    cx.dispatch_action(FocusFilter);
    search_computer(cx, &view);
    cx.simulate_input("report");
    wait_until(cx, &view, "the Everything hit", |v| final_hits(v) == [hit]);
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.search_use_everything = false, cx);
        });
    });
    // The state change re-runs the pending query; Arke's own index is off as well, so the off
    // state shows and the Everything results go.
    wait_for_state(cx, &global, "Everything off", |state| {
        state == EverythingState::Unavailable
    });
    wait_until(cx, &view, "the Everything results gone", |v| {
        v.search_results.is_none()
    });
    view.update(cx, |v, cx| {
        assert_eq!(v.computer_notice_for_test(cx), Some(ComputerNotice::Off));
    });
    let asked = fake.queries().len();
    cx.simulate_input("x");
    settle(cx);
    assert_eq!(
        fake.queries().len(),
        asked,
        "Everything is not asked anymore"
    );
    assert!(fake.launched().is_empty(), "and nothing is started");
    assert!(view.update(cx, |v, _| final_hits(v).is_empty()));
    view.update(cx, |v, cx| {
        assert_eq!(v.computer_notice_for_test(cx), Some(ComputerNotice::Off));
    });
}
