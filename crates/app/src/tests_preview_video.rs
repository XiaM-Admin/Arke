//! GPUI tests for Quick Look's video: the player it starts for a video, what the player reports
//! (metadata, states, frames), the keys that drive it, and the fallbacks when it can't play.

use super::*;
use crate::explorer::{PreviewBody, VideoUiState};
use crate::shell::{VideoCommand, VideoEvent, VideoMeta};
use gpui::{Bounds, Pixels, RenderImage, px};

/// The video volume and mute are shared by the whole process (tests run side by side): the tests
/// that set or read them take turns, as the thumb host tests do for their host.
static VIDEO_PREFS: Mutex<()> = Mutex::new(());

fn previewed(v: &Explorer) -> bool {
    v.preview
        .as_ref()
        .is_some_and(|p| !matches!(p.body, PreviewBody::Loading(_)))
}

/// What the player reports about the file once it is open.
fn meta(duration_ms: u64) -> VideoMeta {
    VideoMeta {
        duration_ms,
        width: 1280,
        height: 720,
        has_audio: true,
    }
}

fn video_state(v: &Explorer) -> Option<VideoUiState> {
    match v.preview.as_ref().map(|p| &p.body) {
        Some(PreviewBody::Video(view)) => Some(view.state),
        _ => None,
    }
}

fn video_position(v: &Explorer) -> Option<u64> {
    match v.preview.as_ref().map(|p| &p.body) {
        Some(PreviewBody::Video(view)) => Some(view.position_ms),
        _ => None,
    }
}

/// What the player on screen reported about the file, once it has.
fn video_meta(v: &Explorer) -> Option<VideoMeta> {
    match v.preview.as_ref().map(|p| &p.body) {
        Some(PreviewBody::Video(view)) => view.meta,
        _ => None,
    }
}

/// The pictures the video on screen has: Windows' frame of the file, then the player's latest one.
struct Frames {
    poster: Option<Arc<RenderImage>>,
    live: Option<Arc<RenderImage>>,
}

fn video_frames(v: &Explorer) -> Option<Frames> {
    match v.preview.as_ref().map(|p| &p.body) {
        Some(PreviewBody::Video(view)) => Some(Frames {
            poster: view.poster.clone(),
            live: view.live.clone(),
        }),
        _ => None,
    }
}

/// A folder at `C:\clips` with `entries`, in a window with room for Quick Look.
fn folder(
    entries: Vec<Entry>,
    cx: &mut TestAppContext,
) -> (Entity<Explorer>, &mut VisualTestContext, Arc<FakeShell>) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\clips", entries);
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\clips");
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    wait_until(cx, &view, "the folder", loaded(r"C:\clips"));
    (view, cx, shell)
}

/// Quick Look open on the folder's only video, with it on screen and its player running.
fn playing<'a>(
    name: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Explorer>, &'a mut VisualTestContext, Arc<FakeShell>) {
    let (view, cx, shell) = folder(vec![file(name, 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the video player", |v| {
        v.video_player_ready_for_test() && video_state(v).is_some()
    });
    (view, cx, shell)
}

/// The same, with files named for the keys the video takes: P, K and M must not type to them.
fn playing_with_typeahead_decoys(
    cx: &mut TestAppContext,
) -> (Entity<Explorer>, &mut VisualTestContext, Arc<FakeShell>) {
    let (view, cx, shell) = folder(
        vec![
            file("clip.mp4", 4096),
            file("mango.txt", 5),
            file("piano.txt", 5),
        ],
        cx,
    );
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the video player", |v| {
        v.video_player_ready_for_test() && video_state(v).is_some()
    });
    (view, cx, shell)
}

/// Space on a video starts exactly one player, with the volume and mute last used, and what the
/// player reports is what Quick Look shows.
#[gpui::test]
fn quick_look_starts_a_player_for_the_video(cx: &mut TestAppContext) {
    let _prefs = VIDEO_PREFS.lock();
    crate::prefs::set_video_volume(0.25);
    crate::prefs::set_video_muted(true);
    let (view, cx, shell) = folder(vec![file("clip.mp4", 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(
        cx,
        &view,
        "the player",
        Explorer::video_player_ready_for_test,
    );
    let opens = shell.video_opens.lock().clone();
    assert_eq!(opens.len(), 1, "one player for Quick Look: {opens:?}");
    let (path, options) = &opens[0];
    assert_eq!(path, &PathBuf::from(r"C:\clips\clip.mp4"));
    assert!(
        !options.autoplay,
        "opened still: Quick Look starts it at Ready, where it stopped last time"
    );
    assert_eq!(options.volume, 0.25, "the volume last used");
    assert!(options.muted, "the mute last chosen");
    assert!(
        options.max_w > 0 && options.max_h > 0,
        "a stage to fit the frames to: {options:?}"
    );

    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "playback", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    assert_eq!(
        view.update(cx, |v, _| video_meta(v)),
        Some(meta(90_000)),
        "the file's own size and length"
    );
    let rows = view.update(cx, |v, _| v.preview_info_for_test());
    let row = |label: String| {
        rows.iter()
            .find(|(l, _)| *l == label)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(
        row(t!("preview.dimensions").to_string()),
        Some(String::from("1280 × 720"))
    );
    assert_eq!(
        row(t!("preview.duration").to_string()),
        Some(String::from("01:30"))
    );

    // Back to what the other tests expect.
    crate::prefs::set_video_volume(1.0);
    crate::prefs::set_video_muted(false);
}

/// The side pane shows Windows' still frame and the details, and never starts a player: only
/// Quick Look plays.
#[gpui::test]
fn the_side_pane_shows_the_video_without_playing_it(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(vec![file("clip.mp4", 4096)], cx);
    view.update(cx, |v, cx| {
        v.preview_pane = true;
        cx.notify();
    });
    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "Windows' frame", |v| {
        video_frames(v).is_some_and(|frames| frames.poster.is_some())
    });
    cx.run_until_parked();
    assert!(shell.video_opens.lock().is_empty(), "the pane never plays");
    assert!(view.update(cx, |v, _| v.video_session.is_none()));
    assert_eq!(
        view.update(cx, |v, _| video_state(v)),
        Some(VideoUiState::Starting)
    );
    let frames = view.update(cx, |v, _| video_frames(v)).expect("a video");
    assert!(frames.poster.is_some(), "the still frame");
    assert!(frames.live.is_none(), "no played frame");
    assert!(
        view.update(cx, |v, _| video_meta(v)).is_none(),
        "nothing reported yet"
    );
    // Only what the player reports is the video's size and length: the still has neither.
    let rows = view.update(cx, |v, _| v.preview_info_for_test());
    let dimensions = t!("preview.dimensions").to_string();
    let duration = t!("preview.duration").to_string();
    assert!(
        !rows
            .iter()
            .any(|(label, _)| *label == dimensions || *label == duration),
        "{rows:?}"
    );
}

/// The player's frames take the stage over from Windows' still, and each replaces the one before.
#[gpui::test]
fn the_first_frame_replaces_the_poster(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing("clip.mp4", cx);
    wait_until(cx, &view, "Windows' frame", |v| {
        video_frames(v).is_some_and(|frames| frames.poster.is_some())
    });
    assert!(
        view.update(cx, |v, _| video_frames(v).unwrap().live)
            .is_none()
    );

    let first = crate::media::bgra_to_render_image(4, 2, vec![0x40; 32]).expect("a frame");
    shell.send_video(VideoEvent::Frame {
        image: Arc::clone(&first),
        position_ms: 1_500,
    });
    wait_until(cx, &view, "the played frame", |v| {
        video_frames(v).is_some_and(|frames| frames.live.is_some())
    });
    assert_eq!(view.update(cx, |v, _| video_position(v)), Some(1_500));
    let live = view
        .update(cx, |v, _| video_frames(v).unwrap().live)
        .expect("the played frame");
    assert!(
        Arc::ptr_eq(&live, &first),
        "the frame the player sent is the one shown"
    );
    assert!(
        view.update(cx, |v, _| video_frames(v).unwrap().poster)
            .is_some(),
        "the still is kept for the pane"
    );
    // Drawn: the frame went to the window's atlas.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(
        cx.update(|window, _| window.has_image_atlas_entry(&live)),
        "the played frame is what the stage draws"
    );

    let second = crate::media::bgra_to_render_image(2, 2, vec![0x80; 16]).expect("a frame");
    shell.send_video(VideoEvent::Frame {
        image: Arc::clone(&second),
        position_ms: 2_000,
    });
    wait_until(cx, &view, "the next frame", |v| {
        video_frames(v)
            .is_some_and(|frames| frames.live.is_some_and(|live| Arc::ptr_eq(&live, &second)))
    });
    assert_eq!(view.update(cx, |v, _| video_position(v)), Some(2_000));
}

/// P and K play and pause (never the list's typeahead), the player's state events show where
/// playback is, and at the end P starts it over from the beginning.
#[gpui::test]
fn p_and_k_play_and_pause_the_video(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing_with_typeahead_decoys(cx);
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });

    // P pauses; "piano.txt" stays unselected.
    cx.simulate_keystrokes("p");
    assert_eq!(shell.video_commands_after_start(), [VideoCommand::Pause]);
    assert_eq!(
        view.update(cx, |v, _| video_state(v)),
        Some(VideoUiState::Paused)
    );
    assert_eq!(
        view.update(cx, |v, _| selected_name(v)),
        Some(String::from("clip.mp4")),
        "the key is not typeahead"
    );
    assert!(view.update(cx, |v, _| v.quick_look));

    // K plays it again; the capital works the same.
    cx.simulate_keystrokes("K");
    assert_eq!(
        shell.video_commands_after_start(),
        [VideoCommand::Pause, VideoCommand::Play]
    );
    assert_eq!(
        view.update(cx, |v, _| video_state(v)),
        Some(VideoUiState::Playing)
    );

    // The player is paused where it is.
    shell.send_video(VideoEvent::State {
        playing: false,
        ended: false,
        position_ms: 4_000,
    });
    wait_until(cx, &view, "paused", |v| {
        video_state(v) == Some(VideoUiState::Paused)
    });
    assert_eq!(view.update(cx, |v, _| video_position(v)), Some(4_000));

    // Every frame showed: the last one stays, and P plays again from the start.
    shell.send_video(VideoEvent::State {
        playing: false,
        ended: true,
        position_ms: 90_000,
    });
    wait_until(cx, &view, "ended", |v| {
        video_state(v) == Some(VideoUiState::Ended)
    });
    cx.simulate_keystrokes("p");
    assert_eq!(
        shell.video_commands_after_start(),
        [
            VideoCommand::Pause,
            VideoCommand::Play,
            VideoCommand::Seek(0),
            VideoCommand::Play,
        ]
    );
    assert_eq!(view.update(cx, |v, _| video_position(v)), Some(0));
    assert_eq!(
        view.update(cx, |v, _| video_state(v)),
        Some(VideoUiState::Playing)
    );
}

/// M mutes and unmutes, the player is told, and the choice is kept for the videos after.
#[gpui::test]
fn m_toggles_the_mute_the_next_video_inherits(cx: &mut TestAppContext) {
    let _prefs = VIDEO_PREFS.lock();
    let (view, cx, shell) = playing_with_typeahead_decoys(cx);
    let before = crate::prefs::video_muted();
    cx.simulate_keystrokes("m");
    assert_eq!(crate::prefs::video_muted(), !before);
    assert_eq!(shell.video_commands(), [VideoCommand::SetMuted(!before)]);
    assert_eq!(
        view.update(cx, |v, _| selected_name(v)),
        Some(String::from("clip.mp4")),
        "the key is not typeahead"
    );
    cx.simulate_keystrokes("M");
    assert_eq!(crate::prefs::video_muted(), before);
    assert_eq!(
        shell.video_commands(),
        [
            VideoCommand::SetMuted(!before),
            VideoCommand::SetMuted(before),
        ]
    );
}

/// ← and → seek five seconds at a time within the video, stopping at its ends, and never move the
/// list's cursor.
#[gpui::test]
fn arrow_keys_seek_within_the_video(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing_with_typeahead_decoys(cx);
    shell.send_video(VideoEvent::Ready(meta(12_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    shell.send_video(VideoEvent::State {
        playing: true,
        ended: false,
        position_ms: 5_000,
    });
    wait_until(cx, &view, "where it is", |v| {
        video_position(v) == Some(5_000)
    });

    cx.simulate_keystrokes("right");
    cx.simulate_keystrokes("right");
    cx.simulate_keystrokes("left");
    cx.simulate_keystrokes("left");
    cx.simulate_keystrokes("left");
    assert_eq!(
        shell.video_commands_after_start(),
        [
            VideoCommand::Seek(10_000),
            VideoCommand::Seek(12_000), // the end
            VideoCommand::Seek(7_000),
            VideoCommand::Seek(2_000),
            VideoCommand::Seek(0), // the start
        ]
    );
    assert_eq!(view.update(cx, |v, _| video_position(v)), Some(0));
    assert_eq!(
        view.update(cx, |v, _| selected_name(v)),
        Some(String::from("clip.mp4")),
        "the list did not move"
    );
    assert!(view.update(cx, |v, _| v.quick_look));
}

/// Space and Esc close Quick Look and stop the player at once; nothing more is asked of it, and a
/// video opened again gets a new one.
#[gpui::test]
fn closing_quick_look_stops_the_player_at_once(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing("clip.mp4", cx);
    let asked = shell.video_commands().len();
    cx.simulate_keystrokes("space");
    assert!(!view.update(cx, |v, _| v.quick_look));
    assert_eq!(shell.stopped_videos(), 1, "closing stops the player");
    assert!(view.update(cx, |v, _| v.video_session.is_none()));
    // Nothing more is asked of the stopped player.
    cx.run_until_parked();
    assert_eq!(shell.video_commands().len(), asked);

    // Esc stops the player opened again the same way.
    cx.simulate_keystrokes("space");
    wait_until(
        cx,
        &view,
        "the player again",
        Explorer::video_player_ready_for_test,
    );
    assert_eq!(shell.video_opens.lock().len(), 2);
    cx.simulate_keystrokes("escape");
    assert!(!view.update(cx, |v, _| v.quick_look));
    assert_eq!(shell.stopped_videos(), 2);
}

/// The user switches to another window: Arke's was in front, and now isn't.
fn switch_away(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.deactivate_window();
}

/// The user comes back to Arke.
fn switch_back(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

/// Switching to another window leaves Quick Look open while its video plays or starts, and the
/// player is left alone. Back in Arke it is still there, and closes as usual.
#[gpui::test]
fn switching_to_another_window_keeps_a_playing_video_open(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing("clip.mp4", cx);

    // The player is still opening the file: Quick Look stays too, or its first moments would
    // depend on how fast the host is.
    switch_away(cx);
    assert!(
        view.update(cx, |v, _| v.quick_look),
        "Quick Look on a video that is starting stays open"
    );
    assert_eq!(shell.stopped_videos(), 0, "the player is left alone");

    switch_back(cx);
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    switch_away(cx);
    assert!(
        view.update(cx, |v, _| v.quick_look),
        "Quick Look on a video that is playing stays open"
    );
    assert_eq!(shell.stopped_videos(), 0, "the player is left alone");
    let asked = shell.video_commands_after_start();
    assert!(asked.is_empty(), "the player isn't paused: {asked:?}");

    // Windows' frame of the file isn't in yet, and the player is starting behind it: Quick Look
    // stays from the moment Space opened it.
    switch_back(cx);
    view.update(cx, |v, cx| {
        v.show_loading_for_test(
            PathBuf::from(r"C:\clips\clip.mp4"),
            file("clip.mp4", 4096),
            Instant::now(),
            cx,
        );
    });
    cx.run_until_parked();
    assert!(
        view.update(cx, |v, _| {
            matches!(
                v.preview.as_ref().map(|p| &p.body),
                Some(PreviewBody::Loading(_))
            ) && v.video_session.is_some()
        }),
        "the video waits for its frame with its player running"
    );
    switch_away(cx);
    assert!(
        view.update(cx, |v, _| v.quick_look),
        "Quick Look on a video waiting for its frame stays open"
    );
    assert_eq!(shell.stopped_videos(), 0, "the player is left alone");

    // Back in Arke it is still there; Space closes it as usual.
    switch_back(cx);
    assert!(view.update(cx, |v, _| v.quick_look));
    cx.simulate_keystrokes("space");
    assert!(!view.update(cx, |v, _| v.quick_look));
    assert_eq!(shell.stopped_videos(), 1, "closing stops the player");
}

/// A video that isn't playing (paused, or at its end): switching to another window closes its
/// Quick Look and stops the player, like any other Quick Look.
#[gpui::test]
fn switching_to_another_window_closes_a_video_that_is_not_playing(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing("clip.mp4", cx);

    // Paused.
    shell.send_video(VideoEvent::State {
        playing: false,
        ended: false,
        position_ms: 4_000,
    });
    wait_until(cx, &view, "paused", |v| {
        video_state(v) == Some(VideoUiState::Paused)
    });
    switch_away(cx);
    assert!(
        !view.update(cx, |v, _| v.quick_look),
        "Quick Look on a paused video closes"
    );
    assert_eq!(shell.stopped_videos(), 1, "its player is stopped");

    // At its end.
    switch_back(cx);
    cx.simulate_keystrokes("space");
    wait_until(
        cx,
        &view,
        "the player again",
        Explorer::video_player_ready_for_test,
    );
    shell.send_video(VideoEvent::State {
        playing: false,
        ended: true,
        position_ms: 90_000,
    });
    wait_until(cx, &view, "ended", |v| {
        video_state(v) == Some(VideoUiState::Ended)
    });
    switch_away(cx);
    assert!(
        !view.update(cx, |v, _| v.quick_look),
        "Quick Look on a video that ended closes"
    );
    assert_eq!(shell.stopped_videos(), 2, "its player is stopped");
}

/// Moving to the next item stops the video that was playing and starts the next one; Quick Look
/// stays open.
#[gpui::test]
fn switching_items_stops_the_played_video(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(vec![file("a.mp4", 4096), file("b.mp4", 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(
        cx,
        &view,
        "the first player",
        Explorer::video_player_ready_for_test,
    );
    assert_eq!(
        shell.video_opens.lock()[0].0,
        PathBuf::from(r"C:\clips\a.mp4")
    );

    // A drag left hanging when the item changed doesn't freeze the next video's time.
    view.update(cx, |v, _| v.video_seek_drag.set(true));
    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "the next player", |_| {
        shell.video_opens.lock().len() == 2
    });
    wait_until(
        cx,
        &view,
        "the next player runs",
        Explorer::video_player_ready_for_test,
    );
    assert_eq!(shell.stopped_videos(), 1, "the video left is stopped");
    assert_eq!(
        shell.video_opens.lock()[1].0,
        PathBuf::from(r"C:\clips\b.mp4")
    );
    assert!(
        view.update(cx, |v, _| v.quick_look),
        "Quick Look stays open"
    );
    shell.send_video(VideoEvent::State {
        playing: true,
        ended: false,
        position_ms: 7_000,
    });
    wait_until(cx, &view, "the next video's time", |v| {
        video_position(v) == Some(7_000)
    });
}

/// A player that stops with an error: the still frame stays under the notice that the format can't
/// be played here, the controls go, and the session is let go.
#[gpui::test]
fn a_video_that_stops_playing_shows_the_notice(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing("clip.mp4", cx);
    wait_until(cx, &view, "Windows' frame", |v| {
        video_frames(v).is_some_and(|frames| frames.poster.is_some())
    });
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });

    shell.send_video(VideoEvent::Error(String::from("no decoder")));
    wait_until(cx, &view, "the notice", |v| {
        video_state(v) == Some(VideoUiState::Unsupported)
    });
    assert_eq!(shell.stopped_videos(), 1);
    assert!(view.update(cx, |v, _| v.video_session.is_none()));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("ql-video-unsupported").is_some(),
        "the unsupported notice is shown"
    );
    assert!(
        cx.debug_bounds("ql-video-seek").is_none(),
        "no controls to seek with"
    );
    // P has nothing to drive now.
    let asked = shell.video_commands().len();
    cx.simulate_keystrokes("p");
    cx.run_until_parked();
    assert_eq!(shell.video_commands().len(), asked);
}

/// A damaged video has no frame to fall back on: it becomes the item's icon and details again,
/// and the player is never started twice for it.
#[gpui::test]
fn a_damaged_video_falls_back_to_its_icon(cx: &mut TestAppContext) {
    let (view, cx, shell) = playing("broken.mp4", cx);
    shell.send_video(VideoEvent::Error(String::from("damaged container")));
    wait_until(cx, &view, "the fallback", |v| {
        matches!(
            v.preview.as_ref().map(|p| &p.body),
            Some(PreviewBody::Nothing)
        )
    });
    assert_eq!(shell.stopped_videos(), 1);
    assert!(view.update(cx, |v, _| v.video_session.is_none()));
    for _ in 0..10 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(shell.video_opens.lock().len(), 1, "no second try");
}

/// A player that can't start at all (the host process won't run) leaves the item's icon, and is
/// not asked again.
#[gpui::test]
fn a_player_that_cannot_start_is_not_retried(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(vec![file("unavailable.mp4", 4096)], cx);
    // The pane reads the preview first: a player asked for before the item is known would be
    // started again once its frame came, and that second try is not what this checks.
    view.update(cx, |v, cx| {
        v.preview_pane = true;
        cx.notify();
    });
    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "the video", |v| video_state(v).is_some());
    cx.simulate_keystrokes("space");
    wait_until(cx, &view, "the fallback", |v| {
        matches!(
            v.preview.as_ref().map(|p| &p.body),
            Some(PreviewBody::Nothing)
        )
    });
    assert_eq!(shell.video_opens.lock().len(), 1, "asked once");
    assert!(
        view.update(cx, |v, _| v.video_session.is_none()),
        "no session left"
    );
    // Reopening Quick Look on the item that fell back to its icon starts nothing hidden.
    cx.simulate_keystrokes("space");
    cx.simulate_keystrokes("space");
    for _ in 0..10 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(shell.video_opens.lock().len(), 1, "never asked again");
}

/// Other files get no player at all, even with Quick Look open.
#[gpui::test]
fn a_file_that_is_not_a_video_starts_no_player(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(vec![file("notes.txt", 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the preview", previewed);
    cx.run_until_parked();
    assert!(
        shell.video_opens.lock().is_empty(),
        "{:?}",
        shell.video_opens.lock()
    );
    assert!(view.update(cx, |v, _| v.video_session.is_none()));
}

/// What the player reports about a portrait phone video.
fn portrait_meta(duration_ms: u64) -> VideoMeta {
    VideoMeta {
        duration_ms,
        width: 1080,
        height: 1920,
        has_audio: true,
    }
}

/// Quick Look's card and stage on screen, once drawn.
fn look_bounds(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let card = cx.debug_bounds("quick-look").expect("the card is drawn");
    let stage = cx.debug_bounds("ql-stage").expect("the stage is drawn");
    (card, stage)
}

/// The plain card's size and the least width a portrait card has, for the window on screen.
fn plain_card(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> (gpui::Size<Pixels>, Pixels) {
    view.update(cx, |v, _| v.look_card_for_test())
}

/// A portrait video gets a tall card once the player has reported its size: the stage's long side
/// went to the player as the frame box (the orientation isn't known when it starts), the card is
/// as tall as the plain one and narrower, and the controls sit in a strip under the picture, not
/// on it.
#[gpui::test]
fn a_portrait_video_gets_a_tall_card(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(vec![file("clip.mp4", 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the player", |v| {
        v.video_player_ready_for_test() && video_state(v).is_some()
    });
    let (_, options) = shell.video_opens.lock()[0].clone();
    assert_eq!(
        options.max_w, options.max_h,
        "the stage's long side on both axes: {options:?}"
    );
    assert!(options.max_w > 0);

    // Until the size is known the card is the plain one.
    let (before, _) = look_bounds(cx);
    assert!(
        before.size.width > before.size.height,
        "the plain card is wide: {:?}",
        before.size
    );

    shell.send_video(VideoEvent::Ready(portrait_meta(90_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    let (card, stage) = look_bounds(cx);
    let (plain, hints_min_w) = plain_card(&view, cx);
    assert_eq!(card.size.height, plain.height, "as tall as the plain card");
    assert!(
        card.size.width < plain.width,
        "narrower than the plain card: {:?} in {:?}",
        card.size,
        plain
    );
    assert!(
        card.size.width >= hints_min_w,
        "wide enough for the controls and key hints: {:?}",
        card.size.width
    );
    assert_eq!(
        stage.size.width, card.size.width,
        "the stage is the card's width"
    );

    // The picture has the stage above the control bar's strip.
    let picture = cx
        .debug_bounds("ql-video-picture")
        .expect("the picture's box");
    let bar = cx.debug_bounds("ql-video-bar").expect("the bar's strip");
    assert_eq!(picture.origin.x, stage.origin.x);
    assert_eq!(
        picture.size.width, stage.size.width,
        "the picture's box is the stage's width"
    );
    assert!(
        bar.origin.y >= picture.origin.y + picture.size.height,
        "the strip is under the picture: bar {:?}, picture {:?}",
        bar,
        picture
    );
    // Within the stage's bottom hairline (`ql-stage`'s box includes its border).
    assert!(
        (bar.origin.y + bar.size.height - (stage.origin.y + stage.size.height)).abs() <= px(1.),
        "the strip ends with the stage: bar bottom {:?}, stage bottom {:?}",
        bar.origin.y + bar.size.height,
        stage.origin.y + stage.size.height
    );
    assert!(
        bar.size.height < crate::theme::scaled_px(80.),
        "a strip, not a share of the stage: {:?}",
        bar.size.height
    );
    let controls = cx.debug_bounds("ql-video-controls").expect("the controls");
    assert!(
        controls.origin.y >= bar.origin.y
            && controls.origin.y + controls.size.height <= bar.origin.y + bar.size.height + px(1.),
        "the controls are in the strip: {controls:?} in {bar:?}"
    );
}

/// A landscape video keeps the wide card and the controls floating over the stage's bottom, as
/// before.
#[gpui::test]
fn a_landscape_video_keeps_the_wide_card(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(vec![file("clip.mp4", 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(cx, &view, "the player", |v| {
        v.video_player_ready_for_test() && video_state(v).is_some()
    });
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    let (card, _) = look_bounds(cx);
    assert_eq!(card.size, plain_card(&view, cx).0);
    assert!(card.size.width > card.size.height, "wide: {:?}", card.size);
    assert!(
        cx.debug_bounds("ql-video-bar").is_none(),
        "no strip: the controls float"
    );
    assert!(
        cx.debug_bounds("ql-video-controls").is_some(),
        "the controls are there"
    );
    assert!(
        cx.debug_bounds("ql-video-picture").is_none(),
        "no picture's box either"
    );
}

/// Stepping down the list, the card follows each item: tall for a portrait video, wide again for
/// a landscape one, and still wide for a picture.
#[gpui::test]
fn stepping_between_portrait_and_landscape_resizes_the_card(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(
        vec![
            file("a.mp4", 4096),
            file("b.mp4", 4096),
            file("c.png", 4096),
        ],
        cx,
    );
    let (plain, _) = plain_card(&view, cx);

    cx.simulate_keystrokes("down space");
    wait_until(
        cx,
        &view,
        "the first player",
        Explorer::video_player_ready_for_test,
    );
    shell.send_video(VideoEvent::Ready(portrait_meta(90_000)));
    wait_until(cx, &view, "the first video's size", |v| {
        video_meta(v).is_some_and(|m| m.height > m.width)
    });
    let (card, _) = look_bounds(cx);
    assert!(card.size.height > card.size.width, "tall: {:?}", card.size);
    assert_eq!(card.size.height, plain.height);

    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "the next player", |_| {
        shell.video_opens.lock().len() == 2
    });
    wait_until(cx, &view, "the next player runs", |v| {
        v.video_player_ready_for_test() && video_state(v).is_some()
    });
    // Until the size is reported, the card is back to the plain one: nothing is left over.
    let (card, _) = look_bounds(cx);
    assert_eq!(card.size, plain, "plain until the size is known");
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "the next video's size", |v| {
        video_meta(v).is_some_and(|m| m.width > m.height)
    });
    let (card, _) = look_bounds(cx);
    assert_eq!(card.size, plain, "wide for a landscape video");

    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "the picture previewed", |v| {
        v.preview
            .as_ref()
            .is_some_and(|p| p.entry.name.as_ref() == "c.png" && previewed(v))
    });
    let (card, _) = look_bounds(cx);
    assert_eq!(card.size, plain, "wide for a picture");
    assert!(cx.debug_bounds("ql-video").is_none(), "no video on screen");
}

// ───────────────────────── Resuming where it stopped ─────────────────────────

/// Where Quick Look would start `path`, as the positions store sees it now.
fn resume_at(path: &std::path::Path, cx: &mut VisualTestContext) -> Option<u64> {
    cx.update(|_, cx| crate::video_positions::VideoPositions::resume_at(path, cx))
}

/// Quick Look open on the folder's only video, with `Ready` reported for it (90 s long) and the
/// player playing from `position_ms`.
fn opened_at(
    position_ms: u64,
    cx: &mut TestAppContext,
) -> (Entity<Explorer>, &mut VisualTestContext, Arc<FakeShell>) {
    let (view, cx, shell) = folder(vec![file("clip.mp4", 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(
        cx,
        &view,
        "the player",
        Explorer::video_player_ready_for_test,
    );
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    shell.send_video(VideoEvent::State {
        playing: true,
        ended: false,
        position_ms,
    });
    wait_until(cx, &view, "playing there", |v| {
        video_position(v) == Some(position_ms) && video_state(v) == Some(VideoUiState::Playing)
    });
    (view, cx, shell)
}

/// A video stopped partway is resumed there next time: the player is opened still, `Ready` is
/// answered with a `Seek` to that spot and a `Play`, and the bar shows it at once.
#[gpui::test]
fn a_video_resumes_where_it_stopped(cx: &mut TestAppContext) {
    let (view, cx, shell) = opened_at(60_000, cx);
    cx.simulate_keystrokes("escape");
    wait_until(cx, &view, "closed", |v| !v.quick_look);
    let path = PathBuf::from(r"C:\clips\clip.mp4");
    assert_eq!(
        resume_at(&path, cx),
        Some(60_000),
        "where it stopped is remembered"
    );

    cx.simulate_keystrokes("space");
    wait_until(cx, &view, "the second player", |_| {
        shell.video_opens.lock().len() == 2
    });
    assert!(
        !shell.video_opens.lock()[1].1.autoplay,
        "opened still the second time too"
    );
    shell.clear_video_commands();
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "resumed", |v| video_position(v) == Some(60_000));
    assert_eq!(
        shell.video_commands(),
        [VideoCommand::Seek(60_000), VideoCommand::Play],
        "Ready is answered with a seek to the spot, then play"
    );
}

/// A video that was watched to the end starts over next time, and isn't remembered.
#[gpui::test]
fn a_finished_video_starts_over(cx: &mut TestAppContext) {
    let (view, cx, shell) = opened_at(88_000, cx);
    shell.send_video(VideoEvent::State {
        playing: false,
        ended: true,
        position_ms: 90_000,
    });
    wait_until(cx, &view, "ended", |v| {
        video_state(v) == Some(VideoUiState::Ended)
    });
    cx.simulate_keystrokes("escape");
    wait_until(cx, &view, "closed", |v| !v.quick_look);
    assert_eq!(
        resume_at(Path::new(r"C:\clips\clip.mp4"), cx),
        None,
        "finished isn't worth going back to"
    );

    cx.simulate_keystrokes("space");
    wait_until(cx, &view, "the second player", |_| {
        shell.video_opens.lock().len() == 2
    });
    shell.clear_video_commands();
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    assert_eq!(
        shell.video_commands(),
        [VideoCommand::Play],
        "from the start, no seek"
    );
}

/// A video only opened for a moment starts over too.
#[gpui::test]
fn a_barely_started_video_starts_over(cx: &mut TestAppContext) {
    let (view, cx, shell) = opened_at(2_000, cx);
    cx.simulate_keystrokes("escape");
    wait_until(cx, &view, "closed", |v| !v.quick_look);
    assert_eq!(resume_at(Path::new(r"C:\clips\clip.mp4"), cx), None);

    cx.simulate_keystrokes("space");
    wait_until(cx, &view, "the second player", |_| {
        shell.video_opens.lock().len() == 2
    });
    shell.clear_video_commands();
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    assert_eq!(shell.video_commands(), [VideoCommand::Play]);
}

/// Stepping to the next item stops the video, and that stop is remembered like a close.
#[gpui::test]
fn stepping_away_records_the_position(cx: &mut TestAppContext) {
    let (view, cx, shell) = folder(vec![file("a.mp4", 4096), file("b.mp4", 4096)], cx);
    cx.simulate_keystrokes("down space");
    wait_until(
        cx,
        &view,
        "the first player",
        Explorer::video_player_ready_for_test,
    );
    shell.send_video(VideoEvent::Ready(meta(90_000)));
    shell.send_video(VideoEvent::State {
        playing: true,
        ended: false,
        position_ms: 45_000,
    });
    wait_until(cx, &view, "at 45 s", |v| video_position(v) == Some(45_000));

    cx.simulate_keystrokes("down");
    wait_until(cx, &view, "the next player", |_| {
        shell.video_opens.lock().len() == 2
    });
    assert_eq!(
        resume_at(Path::new(r"C:\clips\a.mp4"), cx),
        Some(45_000),
        "stepping away is a stop"
    );
    assert_eq!(resume_at(Path::new(r"C:\clips\b.mp4"), cx), None);
}

/// A remembered spot past the end of a file that got shorter isn't resumed: the player starts
/// from the beginning rather than seeking outside it.
#[gpui::test]
fn a_spot_past_the_end_of_a_shorter_file_is_ignored(cx: &mut TestAppContext) {
    let (view, cx, shell) = opened_at(60_000, cx);
    cx.simulate_keystrokes("escape");
    wait_until(cx, &view, "closed", |v| !v.quick_look);

    // The same path, now a 50 s file.
    cx.simulate_keystrokes("space");
    wait_until(cx, &view, "the second player", |_| {
        shell.video_opens.lock().len() == 2
    });
    shell.clear_video_commands();
    shell.send_video(VideoEvent::Ready(VideoMeta {
        duration_ms: 50_000,
        ..meta(50_000)
    }));
    wait_until(cx, &view, "playing", |v| {
        video_state(v) == Some(VideoUiState::Playing)
    });
    assert_eq!(
        shell.video_commands(),
        [VideoCommand::Play],
        "the remembered spot is inside what the file used to be, not what it is"
    );
}
