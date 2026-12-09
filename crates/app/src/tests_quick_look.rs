//! GPUI tests for Quick Look's wheel and zoom.

use super::*;
use crate::explorer::PreviewBody;
use gpui::{Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, point, px};

fn previewed(v: &Explorer) -> bool {
    v.preview
        .as_ref()
        .is_some_and(|p| !matches!(p.body, PreviewBody::Loading(_)))
}

/// A folder with a long text file and enough other items for the list to scroll.
fn long_text_folder() -> Arc<FakeFs> {
    let fs = FakeFs::new();
    let mut entries = vec![file("a.txt", 4000)];
    entries.extend((0..200).map(|i| file(&format!("z{i:03}.bin"), 1)));
    fs.insert_dir(r"C:\q", entries);
    let text = (0..400)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    fs.set_content(Path::new(r"C:\q\a.txt"), text.into_bytes());
    fs
}

/// Quick Look open on the long text file.
fn long_text(cx: &mut TestAppContext) -> (Entity<Explorer>, &mut VisualTestContext) {
    let (view, cx) = setup(
        cx,
        long_text_folder(),
        Arc::new(FakeShell::default()),
        r"C:\q",
    );
    wait_until(cx, &view, "load", loaded(r"C:\q"));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "text previewed", previewed);
    cx.run_until_parked();
    (view, cx)
}

/// The wheel over Quick Look's stage: `lines` (negative = down), with `modifiers`.
fn wheel(cx: &mut VisualTestContext, lines: f32, modifiers: Modifiers) {
    let center = cx
        .debug_bounds("ql-stage")
        .expect("Quick Look should be drawn")
        .center();
    cx.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Lines(point(0., lines)),
        modifiers,
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
}

fn ctrl() -> Modifiers {
    Modifiers {
        control: true,
        ..Modifiers::default()
    }
}

/// The wheel over a text file scrolls it, and only it: the list behind stays put.
#[gpui::test]
fn wheel_scrolls_text_in_quick_look(cx: &mut TestAppContext) {
    let (view, cx) = long_text(cx);
    let list_before = view.update(cx, |v, _| v.list_scroll_for_test().y);
    wheel(cx, -5., Modifiers::none());
    let offset = view.update(cx, |v, _| v.look_scroll.offset().y);
    assert!(offset < px(0.), "the text should scroll, offset {offset:?}");
    assert_eq!(
        view.update(cx, |v, _| v.list_scroll_for_test().y),
        list_before,
        "the list scrolled behind Quick Look"
    );
}

/// Ctrl+wheel makes the text larger (it doesn't scroll it, and the list's icons stay as they
/// are); Ctrl+- and Ctrl+0 step back, and the zoom is dropped when Quick Look closes.
#[gpui::test]
fn ctrl_wheel_zooms_text_in_quick_look(cx: &mut TestAppContext) {
    let (view, cx) = long_text(cx);
    let tall = |cx: &mut VisualTestContext| view.update(cx, |v, _| v.look_scroll.max_offset().y);
    let before = tall(cx);
    let icons = view.update(cx, |v, _| v.icon_size);
    assert!((view.update(cx, |v, _| v.doc_zoom()) - 1.).abs() < f32::EPSILON);

    wheel(cx, 3., ctrl());
    wheel(cx, 3., ctrl());
    let zoom = view.update(cx, |v, _| v.doc_zoom());
    assert!(zoom > 1.2, "two notches in, zoom {zoom}");
    assert_eq!(view.update(cx, |v, _| v.look_scroll.offset().y), px(0.));
    assert!(tall(cx) > before, "larger text makes the page longer");
    assert_eq!(view.update(cx, |v, _| v.icon_size), icons);
    assert!(cx.debug_bounds("ql-doc-zoom").is_some(), "zoom chip shown");

    cx.simulate_keystrokes("ctrl--");
    assert!(view.update(cx, |v, _| v.doc_zoom()) < zoom);
    cx.simulate_keystrokes("ctrl-0");
    assert!((view.update(cx, |v, _| v.doc_zoom()) - 1.).abs() < f32::EPSILON);
    cx.run_until_parked();
    assert!(cx.debug_bounds("ql-doc-zoom").is_none(), "no chip at 100%");
    cx.simulate_keystrokes("ctrl-=");
    assert!(view.update(cx, |v, _| v.doc_zoom()) > 1.);

    // Esc and Space still close it; reopened, it starts at 100%.
    cx.simulate_keystrokes("escape");
    assert!(!view.update(cx, |v, _| v.quick_look));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.simulate_keystrokes("space");
    assert!(view.update(cx, |v, _| v.quick_look));
    assert!((view.update(cx, |v, _| v.doc_zoom()) - 1.).abs() < f32::EPSILON);
    cx.simulate_keystrokes("space");
    assert!(!view.update(cx, |v, _| v.quick_look));
}

/// Page and page count of the PDF on screen.
fn pdf_page(v: &Explorer) -> Option<u32> {
    match v.preview.as_ref().map(|p| &p.body) {
        Some(PreviewBody::Pdf(view)) if view.render.pages == 5 => Some(view.page),
        _ => None,
    }
}

/// On a PDF the wheel turns pages; zoomed in, it first scrolls the page, then turns to the next
/// one at its top.
#[gpui::test]
fn wheel_turns_pdf_pages_after_scrolling_them(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("a.pdf", 100)]);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\p");
    wait_until(cx, &view, "load", loaded(r"C:\p"));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "page 0", |v| pdf_page(v) == Some(0));
    cx.run_until_parked();

    wheel(cx, -3., Modifiers::none());
    wait_until(cx, &view, "page 1", |v| pdf_page(v) == Some(1));
    wheel(cx, 3., Modifiers::none());
    wait_until(cx, &view, "back to page 0", |v| pdf_page(v) == Some(0));

    // Zoomed in, the page is taller than the stage and is rendered for the larger box.
    let fitted = shell
        .pdf_renders
        .lock()
        .last()
        .map(|r| r.2)
        .expect("rendered");
    wheel(cx, 3., ctrl());
    wheel(cx, 3., ctrl());
    wheel(cx, 3., ctrl());
    // The larger render runs in the background.
    let rendered_larger = || {
        shell
            .pdf_renders
            .lock()
            .last()
            .is_some_and(|r| r.2.1 > fitted.1)
    };
    wait_until(cx, &view, "zoomed page rendered larger", |_| {
        rendered_larger()
    });
    assert_eq!(view.update(cx, |v, _| pdf_page(v)), Some(0));
    assert!(view.update(cx, |v, _| v.look_scroll.max_offset().y) > px(0.));

    wheel(cx, -1., Modifiers::none());
    assert!(
        view.update(cx, |v, _| v.look_scroll.offset().y) < px(0.),
        "the first notch scrolls the page"
    );
    assert_eq!(view.update(cx, |v, _| pdf_page(v)), Some(0));
    // Stop once the turn is asked for: the page renders in the background, and more notches
    // before it lands would scroll the new page.
    let turning_to = |v: &Explorer| match v.preview.as_ref().map(|p| &p.body) {
        Some(PreviewBody::Pdf(view)) => Some(view.turning_to()),
        _ => None,
    };
    for _ in 0..60 {
        if view.update(cx, |v, _| turning_to(v)) == Some(1) {
            break;
        }
        wheel(cx, -3., Modifiers::none());
    }
    wait_until(cx, &view, "page 1 after scrolling", |v| {
        pdf_page(v) == Some(1)
    });
    assert_eq!(
        view.update(cx, |v, _| v.look_scroll.offset().y),
        px(0.),
        "the next page starts at its top"
    );
}

/// A folder at `C:\pics` with one picture larger than Quick Look's stage at actual size (2400 ×
/// 1600 device pixels: 1200 × 800 at the test's 2× scale), and Quick Look open on it.
fn big_picture(cx: &mut TestAppContext) -> (Entity<Explorer>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\pics", vec![file("sky.png", 100)]);
    fs.set_content(Path::new(r"C:\pics\sky.png"), png_bytes(2400, 1600));
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), r"C:\pics");
    wait_until(cx, &view, "load", loaded(r"C:\pics"));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "picture previewed", |v| {
        matches!(
            v.preview.as_ref().map(|p| &p.body),
            Some(PreviewBody::Image { .. })
        )
    });
    cx.run_until_parked();
    (view, cx)
}

/// Where the picture may be dragged to: it can't be pulled off its edges, and one smaller than
/// the stage stays centered.
fn panned_to(pan: Pixels, by: Pixels, content: Pixels, view: Pixels) -> Pixels {
    if content > view {
        (pan + by).max(view - content).min(px(0.))
    } else {
        (view - content) / 2.
    }
}

/// Quick Look pictures: at fit a drag neither moves anything nor counts as a click; the click
/// switches to actual size, larger than the stage, and a drag then pans the picture to show its
/// other parts, without switching back to fit when the button is let go.
#[gpui::test]
fn dragging_pans_a_zoomed_image(cx: &mut TestAppContext) {
    let (view, cx) = big_picture(cx);
    let stage = cx
        .debug_bounds("ql-stage")
        .expect("Quick Look drawn")
        .center();

    // At fit the whole picture is in view: the drag leaves it where it is.
    let to = stage - point(px(80.), px(40.));
    cx.simulate_mouse_down(stage, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    let (on, _, pan, _) = view.update(cx, |v, _| v.image_zoom_for_test());
    assert!(
        !on,
        "a drag isn't a click: it doesn't switch to actual size"
    );
    assert_eq!(pan, point(px(0.), px(0.)));
    assert!(
        view.update(cx, |v, _| v.quick_look),
        "a drag inside the card doesn't dismiss Quick Look"
    );

    // A click switches to actual size (larger than the stage), centered on the click.
    cx.simulate_click(stage, Modifiers::none());
    cx.run_until_parked();
    let (on, _, before, view_size) = view.update(cx, |v, _| v.image_zoom_for_test());
    assert!(on, "the click switched to actual size");

    // Hold and drag: the picture follows the pointer.
    cx.simulate_mouse_down(stage, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let (on, _, after, _) = view.update(cx, |v, _| v.image_zoom_for_test());
    assert!(on, "letting go of a drag doesn't switch back to fit");
    let scale = cx.update(|window, _| window.scale_factor());
    let content = gpui::size(px(2400. / scale), px(1600. / scale));
    assert_eq!(
        after,
        point(
            panned_to(before.x, px(-80.), content.width, view_size.width),
            panned_to(before.y, px(-40.), content.height, view_size.height),
        ),
        "the picture followed the pointer, within its edges"
    );
    assert!(
        after.x < before.x && after.y < before.y,
        "the drag moved the picture: {} -> {}",
        before,
        after
    );
}

/// Quick Look PDFs zoomed past fitting: holding the button and dragging pans the page, stopping
/// at its edges, and a drag doesn't turn the page.
#[gpui::test]
fn dragging_pans_a_zoomed_pdf(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("a.pdf", 100)]);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\p");
    wait_until(cx, &view, "load", loaded(r"C:\p"));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "page 0", |v| pdf_page(v) == Some(0));
    cx.run_until_parked();

    // At fit the page is all in view: a drag doesn't move it.
    let stage = cx
        .debug_bounds("ql-stage")
        .expect("Quick Look drawn")
        .center();
    let up = stage - point(px(0.), px(100.));
    cx.simulate_mouse_down(stage, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(up, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(up, MouseButton::Left, Modifiers::none());
    assert_eq!(
        view.update(cx, |v, _| v.look_scroll.offset()),
        point(px(0.), px(0.))
    );

    // Zoomed in, the page is taller than the stage: dragging it up shows its lower part.
    wheel(cx, 3., ctrl());
    wheel(cx, 3., ctrl());
    wheel(cx, 3., ctrl());
    let max = view.update(cx, |v, _| v.look_scroll.max_offset());
    assert!(max.y > px(0.), "the page should be scrollable, max {max:?}");
    cx.run_until_parked();

    cx.simulate_mouse_down(stage, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(up, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(up, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let after = view.update(cx, |v, _| v.look_scroll.offset());
    assert_eq!(after.y, px(-100.).max(-max.y), "the page followed the drag");
    assert_eq!(
        view.update(cx, |v, _| pdf_page(v)),
        Some(0),
        "a drag doesn't turn the page"
    );
    assert!(
        view.update(cx, |v, _| v.quick_look),
        "a drag inside the card doesn't dismiss Quick Look"
    );

    // Dragging back past the top stops at the top.
    let down = up + point(px(0.), px(140.));
    cx.simulate_mouse_down(up, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(down, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(down, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        view.update(cx, |v, _| v.look_scroll.offset().y),
        px(0.),
        "the page can't be dragged past its top"
    );
}

/// A click on the footer hint `id`, once it is drawn.
fn click_hint(cx: &mut VisualTestContext, id: &'static str) {
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} should be drawn"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

/// A folder of two text files and a subfolder, in a window with room for the hints.
fn hints_folder(cx: &mut TestAppContext) -> (Entity<Explorer>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\q",
        vec![dir("sub"), file("a.txt", 5), file("b.txt", 5)],
    );
    fs.insert_dir(r"C:\q\sub", vec![file("inner.txt", 1)]);
    fs.set_content(Path::new(r"C:\q\a.txt"), b"hello".to_vec());
    fs.set_content(Path::new(r"C:\q\b.txt"), b"world".to_vec());
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), r"C:\q");
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    wait_until(cx, &view, "load", loaded(r"C:\q"));
    (view, cx)
}

fn showing(name: &'static str) -> impl Fn(&Explorer) -> bool {
    move |v: &Explorer| {
        v.preview
            .as_ref()
            .is_some_and(|p| p.entry.name.as_ref() == name)
    }
}

/// The footer's hints are buttons: they step the list and open, "previous" is disabled on the
/// first item, and the keys keep working after a click.
#[gpui::test]
fn footer_hints_step_and_open(cx: &mut TestAppContext) {
    let (view, cx) = hints_folder(cx);
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the folder's preview", showing("sub"));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("ql-hint-open").is_some(),
        "the hints are drawn"
    );

    // The first item: "previous" is drawn, dimmed, and does nothing.
    click_hint(cx, "ql-hint-prev");
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["sub"]);
    assert!(view.update(cx, |v, _| v.quick_look));

    click_hint(cx, "ql-hint-next");
    wait_until(cx, &view, "the next file", showing("a.txt"));
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["a.txt"]);
    assert!(
        view.update(cx, |v, _| v.quick_look),
        "a hint click doesn't dismiss the card"
    );

    click_hint(cx, "ql-hint-prev");
    wait_until(cx, &view, "back to the folder", showing("sub"));

    // The keys still work after clicks.
    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "down still steps", showing("a.txt"));
    cx.simulate_keystrokes("up");
    wait_until(cx, &view, "up still steps", showing("sub"));

    // "open" enters the folder and Quick Look closes.
    click_hint(cx, "ql-hint-open");
    wait_until(cx, &view, "entered", loaded(r"C:\q\sub"));
    assert!(!view.update(cx, |v, _| v.quick_look));
}

/// "close" is a button too: it closes Quick Look, and Space and Esc still open and close it.
#[gpui::test]
fn footer_hint_close_closes_quick_look(cx: &mut TestAppContext) {
    let (view, cx) = hints_folder(cx);
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the folder's preview", showing("sub"));
    click_hint(cx, "ql-hint-close");
    assert!(!view.update(cx, |v, _| v.quick_look));
    cx.simulate_keystrokes("space");
    assert!(view.update(cx, |v, _| v.quick_look), "Space still opens it");
    cx.simulate_keystrokes("escape");
    assert!(!view.update(cx, |v, _| v.quick_look), "Esc still closes it");
}

/// The hints stop left of the position, and a card too narrow for them draws none.
#[gpui::test]
fn footer_hints_fit_beside_the_position(cx: &mut TestAppContext) {
    let (view, cx) = hints_folder(cx);
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the folder's preview", showing("sub"));
    cx.run_until_parked();
    let hints = cx
        .debug_bounds("ql-hint-close")
        .expect("the last hint is drawn")
        .right();
    let steps = cx
        .debug_bounds("ql-prev-item")
        .expect("the step button is drawn")
        .left();
    assert!(
        hints <= steps,
        "the hints end at {hints:?}, the position starts at {steps:?}"
    );

    // Narrower than the hints' minimum: none are drawn, the step buttons keep their room.
    cx.simulate_resize(gpui::size(px(700.), px(800.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("ql-hints").is_none(), "no hints");
    assert!(cx.debug_bounds("ql-prev-item").is_some(), "still the steps");

    // The narrowest card that shows them: the card is `look_hints_min_w()` wide here, and the
    // hints still stop short of the position.
    cx.simulate_resize(gpui::size(px(728.), px(800.)));
    cx.run_until_parked();
    let hints = cx
        .debug_bounds("ql-hint-close")
        .expect("the hints are drawn at the minimum width")
        .right();
    let steps = cx
        .debug_bounds("ql-prev-item")
        .expect("the step button is drawn")
        .left();
    assert!(
        hints <= steps,
        "no clipping at the minimum: {hints:?} / {steps:?}"
    );
}

/// A multi-page PDF's page hints turn pages, both ways.
#[gpui::test]
fn footer_hints_turn_pdf_pages(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("a.pdf", 100)]);
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), r"C:\p");
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    wait_until(cx, &view, "load", loaded(r"C:\p"));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the first page", |v| pdf_page(v) == Some(0));

    click_hint(cx, "ql-hint-page-next");
    wait_until(cx, &view, "the second page", |v| pdf_page(v) == Some(1));
    click_hint(cx, "ql-hint-page-prev");
    wait_until(cx, &view, "the first page again", |v| {
        pdf_page(v) == Some(0)
    });
    assert!(view.update(cx, |v, _| v.quick_look));
}

/// The picture on screen: displayed size and quarter turns.
fn image_state(v: &Explorer) -> Option<(u32, u32, u8)> {
    match v.preview.as_ref().map(|p| &p.body) {
        Some(PreviewBody::Image {
            width,
            height,
            rotation,
            ..
        }) => Some((*width, *height, *rotation)),
        _ => None,
    }
}

/// A one-picture folder in Quick Look.
fn picture(cx: &mut TestAppContext) -> (Entity<Explorer>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\art", vec![file("logo.svg", 120)]);
    fs.set_content(
        Path::new(r"C:\art\logo.svg"),
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#.to_vec(),
    );
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), r"C:\art");
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    wait_until(cx, &view, "load", loaded(r"C:\art"));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the picture", |v| {
        image_state(v) == Some((1600, 800, 0))
    });
    cx.run_until_parked();
    (view, cx)
}

/// Ctrl+Shift++ and Ctrl+Shift+- turn the picture; Ctrl+= / Ctrl+- still zoom the text preview.
#[gpui::test]
fn ctrl_shift_turns_the_picture(cx: &mut TestAppContext) {
    let (view, cx) = picture(cx);

    cx.simulate_keystrokes("ctrl-shift-=");
    assert_eq!(view.update(cx, |v, _| image_state(v)), Some((800, 1600, 1)));
    // The footer button runs the same turn: and the keys still work after a click.
    click_hint(cx, "ql-hint-rotate-left");
    assert_eq!(view.update(cx, |v, _| image_state(v)), Some((1600, 800, 0)));
    cx.simulate_keystrokes("ctrl-shift-=");
    cx.simulate_keystrokes("ctrl-shift-=");
    assert_eq!(view.update(cx, |v, _| image_state(v)), Some((1600, 800, 2)));
    // The dimensions line still reports the file's own size.
    let meta = view.update(cx, |v, _| v.look_meta_for_test());
    assert!(meta.contains("1600 × 800"), "meta: {meta}");
}

/// A PDF page turns a quarter turn each press; turning pages keeps the rotation.
#[gpui::test]
fn ctrl_shift_turns_the_pdf_and_page_turns_keep_it(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\p", vec![file("a.pdf", 100)]);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\p");
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    wait_until(cx, &view, "load", loaded(r"C:\p"));
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "page 0", |v| pdf_page(v) == Some(0));
    assert!(shell.pdf_rotations.lock().last() == Some(&0));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("ql-hint-rotate-right").is_some(),
        "a PDF shows the rotate hints when they fit"
    );

    cx.simulate_keystrokes("ctrl-shift-=");
    assert_eq!(
        view.update(cx, |v, _| v.pdf_rotate_for_test()),
        1,
        "clock-wise is one quarter"
    );
    wait_until(cx, &view, "turned page", |_| {
        shell.pdf_rotations.lock().last() == Some(&1)
    });

    // A page turn keeps the rotation.
    wheel(cx, -3., Modifiers::none());
    wait_until(cx, &view, "page 1", |v| pdf_page(v) == Some(1));
    assert_eq!(view.update(cx, |v, _| v.pdf_rotate_for_test()), 1);

    cx.simulate_keystrokes("ctrl-shift--");
    assert_eq!(view.update(cx, |v, _| v.pdf_rotate_for_test()), 0);
    cx.simulate_keystrokes("ctrl-shift--");
    assert_eq!(
        view.update(cx, |v, _| v.pdf_rotate_for_test()),
        3,
        "counter-clockwise wraps to three quarters"
    );
    assert!(view.update(cx, |v, _| v.quick_look));
}
