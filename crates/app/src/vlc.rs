//! libVLC 3.0 playback for the `--video-host` process (`video_host.rs`).
//!
//! Replaces the Media Foundation engine: the pinned libVLC runtime is loaded from the private
//! directory the application prepared ([`crate::vlc_runtime`]), never from a system VLC, `PATH`,
//! the current directory or the media's own folder.
//!
//! The picture takes the stable memory-output (`vmem`) interface: libVLC's own video-output thread
//! converts and scales the picture into a slot of the shared frame ring ([`Command::Open`]'s
//! `frames`), and the display callback publishes that slot. Nothing is copied a second time on the
//! way to the UI, and the frame rate follows the playback clock instead of a fixed timer.
//!
//! Subtitle rendering is libVLC's (`subsdec` + `libass` + a FreeType text renderer), so embedded
//! ASS styling and attached fonts look as they do in VLC. Track selection reads the engine's own
//! state: a setter returning success is not proof, the published snapshot comes from the engine's
//! track descriptions.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows::core::PCSTR;

use crate::video_host::{Command, Event, FrameLayout, MappedFrames, Track, TrackKind};
use parking_lot::Mutex;

/// How often the position and track state are refreshed while playing.
const STATE: Duration = Duration::from_millis(250);
/// How often the host polls for a newly published frame and engine state.
const POLL_PLAYING: Duration = Duration::from_millis(2);
const POLL_IDLE: Duration = Duration::from_millis(20);
/// How long `Ready` waits for the output size of a picture track whose container gave none.
/// Some decoders (WMV2 via ASF, seen with the reviewed payload) don't spin the video output at
/// all while paused, so an unbounded wait would deadlock the app's Ready→Play handshake.
#[cfg(not(test))]
const VIDEO_SIZE_WAIT: Duration = Duration::from_millis(1_500);
#[cfg(test)]
const VIDEO_SIZE_WAIT: Duration = Duration::from_millis(30);
/// Play asked (or a seek issued) and no picture reached the output for this long: the file
/// decodes nowhere (a rotation against vmem, a truncated or junk container) and the session says
/// so instead of leaving Quick Look waiting forever. Wall time, not position: an immediate resume
/// near the end must not be mistaken for a stall, and a file shorter than the limit still ends
/// as a visible failure through the ended state.
#[cfg(not(test))]
const SILENT_LIMIT: Duration = Duration::from_secs(8);
#[cfg(test)]
const SILENT_LIMIT: Duration = Duration::from_millis(60);
/// Two speeds closer than this are the same one (the engine reports floats).
const RATE_EPS: f32 = 0.001;

// libVLC 3.x event ids we act on (`sdk/include/vlc/libvlc_events.h`).
const EV_PLAYING: c_int = 0x104;
const EV_PAUSED: c_int = 0x105;
const EV_STOPPED: c_int = 0x106;
const EV_END_REACHED: c_int = 0x109;
const EV_ERROR: c_int = 0x10a;
const EV_LENGTH_CHANGED: c_int = 0x111;
/// Audio, video or subtitle streams appeared, disappeared or changed selection.
const EV_ES_ADDED: c_int = 0x114;
const EV_ES_DELETED: c_int = 0x115;
const EV_ES_SELECTED: c_int = 0x116;

/// `libvlc_state_t`.
const STATE_ENDED: c_int = 6;

/// `libvlc_media_slave_type_t::libvlc_media_slave_type_subtitle`.
const SLAVE_SUBTITLE: c_int = 0;

/// `libvlc_media_parse_flag_t`: parse locally, never over the network.
const PARSE_LOCAL: c_int = 0x00;
/// `libvlc_media_parsed_status_t::libvlc_media_parsed_status_done`.
const PARSED_DONE: c_int = 4;
/// `libvlc_track_type_t::libvlc_track_video`.
const TRACK_VIDEO: c_int = 1;

/// `libvlc_media_track_t` as 3.x lays it out: enough to read the type and the picture size, which
/// is what Quick Look needs before a frame exists.
#[repr(C)]
struct MediaTrack {
    codec: u32,
    original_fourcc: u32,
    id: c_int,
    track_type: c_int,
    profile: c_int,
    level: c_int,
    /// `libvlc_audio_track_t *` / `libvlc_video_track_t *` / `libvlc_subtitle_track_t *`.
    detail: *mut c_void,
    bitrate: c_uint,
    language: *mut c_char,
    description: *mut c_char,
}

/// Prefix of the pinned `libvlc_video_track_t`, including SAR and orientation.
#[repr(C)]
struct VideoTrackHead {
    height: c_uint,
    width: c_uint,
    sar_num: c_uint,
    sar_den: c_uint,
    frame_rate_num: c_uint,
    frame_rate_den: c_uint,
    orientation: c_int,
}

#[derive(Clone, Copy, Debug)]
struct VisibleGeometry {
    width: u32,
    height: u32,
    sar_num: u32,
    sar_den: u32,
    orientation: c_int,
    /// The track's frame rate numerator and denominator (0 when it doesn't say).
    frame_rate_num: u32,
    frame_rate_den: u32,
}

impl VisibleGeometry {
    fn display_size(self) -> Result<(u32, u32), &'static str> {
        if self.width < 2 || self.height < 2 || !(0..=7).contains(&self.orientation) {
            return Err("invalid selected video geometry");
        }
        let (num, den) = if self.sar_num == 0 || self.sar_den == 0 {
            (1, 1)
        } else {
            (self.sar_num, self.sar_den)
        };
        let w = (u64::from(self.width) * u64::from(num) + u64::from(den) / 2) / u64::from(den);
        let Ok(w) = u32::try_from(w) else {
            return Err("video aspect ratio overflow");
        };
        let w = w.max(2);
        // Orientations 4..7 transpose the axes; vmem applies that rotation itself.
        Ok(if self.orientation >= 4 {
            (self.height, w)
        } else {
            (w, self.height)
        })
    }

    /// One frame's duration in milliseconds, from the track's own frame rate; 0 when the file
    /// doesn't report one.
    fn frame_ms(self) -> Option<u32> {
        if self.frame_rate_num == 0 || self.frame_rate_den == 0 {
            return None;
        }
        let ms = 1000. * f64::from(self.frame_rate_den) / f64::from(self.frame_rate_num);
        (ms.is_finite() && ms > 0.).then(|| ms.round().clamp(1., 1000.) as u32)
    }
}

// ───────────────────────── the loaded library ─────────────────────────

type Raw = *mut c_void;

/// A `libvlc_track_description_t` node; the list is owned by libVLC and released with
/// `libvlc_track_description_list_release`.
#[repr(C)]
struct TrackDescription {
    id: c_int,
    name: *mut c_char,
    next: *mut Self,
}

type FnVersion = unsafe extern "C" fn() -> *const c_char;
type FnNew = unsafe extern "C" fn(c_int, *const *const c_char) -> Raw;
type FnRelease = unsafe extern "C" fn(Raw);
type FnMediaNewPath = unsafe extern "C" fn(Raw, *const c_char) -> Raw;
type FnMediaNewLocation = unsafe extern "C" fn(Raw, *const c_char) -> Raw;
type FnMediaRelease = unsafe extern "C" fn(Raw);
type FnPlayerNew = unsafe extern "C" fn(Raw) -> Raw;
type FnPlayerRelease = unsafe extern "C" fn(Raw);
type FnPlayerPlay = unsafe extern "C" fn(Raw) -> c_int;
type FnPlayerStop = unsafe extern "C" fn(Raw);
type FnPlayerSetPause = unsafe extern "C" fn(Raw, c_int);
type FnPlayerIsPlaying = unsafe extern "C" fn(Raw) -> c_int;
type FnPlayerGetState = unsafe extern "C" fn(Raw) -> c_int;
type FnPlayerGetLength = unsafe extern "C" fn(Raw) -> i64;
type FnPlayerGetTime = unsafe extern "C" fn(Raw) -> i64;
type FnPlayerSetTime = unsafe extern "C" fn(Raw, i64);
type FnPlayerSetRate = unsafe extern "C" fn(Raw, f32) -> c_int;
type FnPlayerGetRate = unsafe extern "C" fn(Raw) -> f32;
type FnPlayerNextFrame = unsafe extern "C" fn(Raw);
type FnPlayerGetFps = unsafe extern "C" fn(Raw) -> f32;
type FnEventManager = unsafe extern "C" fn(Raw) -> Raw;
type FnEventAttach = unsafe extern "C" fn(Raw, c_int, Option<EventCallback>, *mut c_void) -> c_int;
type FnEventDetach = unsafe extern "C" fn(Raw, c_int, Option<EventCallback>, *mut c_void);
type FnAudioSetVolume = unsafe extern "C" fn(Raw, c_int) -> c_int;
type FnAudioSetMute = unsafe extern "C" fn(Raw, c_int);
type FnAudioTrackCount = unsafe extern "C" fn(Raw) -> c_int;
type FnAudioGetTrack = unsafe extern "C" fn(Raw) -> c_int;
type FnAudioSetTrack = unsafe extern "C" fn(Raw, c_int) -> c_int;
type FnAudioTrackDescription = unsafe extern "C" fn(Raw) -> *mut TrackDescription;
type FnGetSpu = unsafe extern "C" fn(Raw) -> c_int;
type FnSetSpu = unsafe extern "C" fn(Raw, c_int) -> c_int;
type FnSpuDescription = unsafe extern "C" fn(Raw) -> *mut TrackDescription;
type FnSpuCount = unsafe extern "C" fn(Raw) -> c_int;
type FnTrackDescriptionRelease = unsafe extern "C" fn(*mut TrackDescription);
type FnAddSlave = unsafe extern "C" fn(Raw, c_int, *const c_char, bool) -> c_int;
type FnMediaAddOption = unsafe extern "C" fn(Raw, *const c_char);
type FnMediaParseWithOptions = unsafe extern "C" fn(Raw, c_int, c_int) -> c_int;
type FnMediaGetParsedStatus = unsafe extern "C" fn(Raw) -> c_int;
type FnMediaGetDuration = unsafe extern "C" fn(Raw) -> i64;
type FnMediaTracksGet = unsafe extern "C" fn(Raw, *mut *mut *mut MediaTrack) -> c_uint;
type FnMediaTracksRelease = unsafe extern "C" fn(*mut *mut MediaTrack, c_uint);
type FnVideoSetFormatCallbacks = unsafe extern "C" fn(Raw, Option<VmemSetup>, Option<VmemCleanup>);
type FnVideoSetCallbacks =
    unsafe extern "C" fn(Raw, Option<VmemLock>, Option<VmemUnlock>, Option<VmemDisplay>, Raw);

/// `void (*libvlc_callback_t)(const struct libvlc_event_t *, void *)`. The event payload is not
/// read: the player queries the engine for the facts it publishes.
type EventCallback = unsafe extern "C" fn(*const c_void, *mut c_void);

type VmemSetup = unsafe extern "C" fn(
    *mut Raw,
    *mut c_char,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
) -> c_uint;
type VmemCleanup = unsafe extern "C" fn(Raw);
type VmemLock = unsafe extern "C" fn(Raw, *mut *mut c_void) -> *mut c_void;
type VmemUnlock = unsafe extern "C" fn(Raw, Raw, *const *mut c_void);
type VmemDisplay = unsafe extern "C" fn(Raw, Raw);

/// The pinned libVLC entry points this host uses. Loaded once per process.
struct Lib {
    instance_new: FnNew,
    instance_release: FnRelease,
    media_new_path: FnMediaNewPath,
    media_new_location: FnMediaNewLocation,
    media_release: FnMediaRelease,
    player_new: FnPlayerNew,
    player_release: FnPlayerRelease,
    player_play: FnPlayerPlay,
    player_stop: FnPlayerStop,
    player_set_pause: FnPlayerSetPause,
    player_is_playing: FnPlayerIsPlaying,
    player_get_state: FnPlayerGetState,
    player_get_length: FnPlayerGetLength,
    player_get_time: FnPlayerGetTime,
    player_set_time: FnPlayerSetTime,
    player_set_rate: FnPlayerSetRate,
    player_get_rate: FnPlayerGetRate,
    player_next_frame: FnPlayerNextFrame,
    player_get_fps: FnPlayerGetFps,
    event_manager: FnEventManager,
    event_attach: FnEventAttach,
    event_detach: FnEventDetach,
    audio_set_volume: FnAudioSetVolume,
    audio_set_mute: FnAudioSetMute,
    audio_track_count: FnAudioTrackCount,
    audio_get_track: FnAudioGetTrack,
    video_get_track: FnAudioGetTrack,
    audio_set_track: FnAudioSetTrack,
    audio_track_description: FnAudioTrackDescription,
    get_spu: FnGetSpu,
    set_spu: FnSetSpu,
    spu_description: FnSpuDescription,
    spu_count: FnSpuCount,
    track_description_release: FnTrackDescriptionRelease,
    add_slave: FnAddSlave,
    media_add_option: FnMediaAddOption,
    media_parse_with_options: FnMediaParseWithOptions,
    media_get_parsed_status: FnMediaGetParsedStatus,
    media_get_duration: FnMediaGetDuration,
    media_tracks_get: FnMediaTracksGet,
    media_tracks_release: FnMediaTracksRelease,
    video_set_format_callbacks: FnVideoSetFormatCallbacks,
    video_set_callbacks: FnVideoSetCallbacks,
}

/// One libVLC export by name, as the alias its documented C signature has.
///
/// # Safety
/// `module` must be the handle of the loaded libVLC, and `T` must be that export's signature.
unsafe fn symbol<T: Copy>(module: isize, name: &str) -> Result<T, String> {
    let mut buf = Vec::with_capacity(name.len() + 1);
    buf.extend_from_slice(name.as_bytes());
    buf.push(0);
    // SAFETY: the module handle is live and the name is NUL-terminated.
    match unsafe {
        GetProcAddress(
            windows::Win32::Foundation::HMODULE(module as *mut c_void),
            PCSTR(buf.as_ptr()),
        )
    } {
        // SAFETY: the export's documented C signature is the alias `T`, and the caller only
        // stores the pointer in that alias.
        Some(f) => Ok(unsafe { std::mem::transmute_copy::<_, T>(&f) }),
        None => Err(format!("the runtime is missing `{name}`")),
    }
}

impl Lib {
    /// Loads `libvlc.dll` from `dir` and resolves every entry point this host needs.
    fn load(dir: &Path) -> Result<(Self, String), String> {
        let dll = dir.join("libvlc.dll");
        let wide = windows::core::HSTRING::from(dll.as_os_str());
        // SAFETY: a loader call with a NUL-terminated path that `wide` owns for the call.
        let module = unsafe { LoadLibraryExW(&wide, None, LOAD_WITH_ALTERED_SEARCH_PATH) }
            .map_err(|e| format!("libVLC can't be loaded from {}: {e}", dir.display()))?;
        let module = module.0 as isize;

        // SAFETY: `module` is the handle returned above; every name is a documented 3.x export
        // whose signature matches the alias it is stored in.
        // SAFETY: as above.
        unsafe {
            let version: FnVersion = symbol(module, "libvlc_get_version")?;
            let version = CStr::from_ptr(version()).to_string_lossy().into_owned();
            Ok((
                Self {
                    instance_new: symbol(module, "libvlc_new")?,
                    instance_release: symbol(module, "libvlc_release")?,
                    media_new_path: symbol(module, "libvlc_media_new_path")?,
                    media_new_location: symbol(module, "libvlc_media_new_location")?,
                    media_release: symbol(module, "libvlc_media_release")?,
                    player_new: symbol(module, "libvlc_media_player_new_from_media")?,
                    player_release: symbol(module, "libvlc_media_player_release")?,
                    player_play: symbol(module, "libvlc_media_player_play")?,
                    player_stop: symbol(module, "libvlc_media_player_stop")?,
                    player_set_pause: symbol(module, "libvlc_media_player_set_pause")?,
                    player_is_playing: symbol(module, "libvlc_media_player_is_playing")?,
                    player_get_state: symbol(module, "libvlc_media_player_get_state")?,
                    player_get_length: symbol(module, "libvlc_media_player_get_length")?,
                    player_get_time: symbol(module, "libvlc_media_player_get_time")?,
                    player_set_time: symbol(module, "libvlc_media_player_set_time")?,
                    player_set_rate: symbol(module, "libvlc_media_player_set_rate")?,
                    player_get_rate: symbol(module, "libvlc_media_player_get_rate")?,
                    player_next_frame: symbol(module, "libvlc_media_player_next_frame")?,
                    player_get_fps: symbol(module, "libvlc_media_player_get_fps")?,
                    event_manager: symbol(module, "libvlc_media_player_event_manager")?,
                    event_attach: symbol(module, "libvlc_event_attach")?,
                    event_detach: symbol(module, "libvlc_event_detach")?,
                    audio_set_volume: symbol(module, "libvlc_audio_set_volume")?,
                    audio_set_mute: symbol(module, "libvlc_audio_set_mute")?,
                    audio_track_count: symbol(module, "libvlc_audio_get_track_count")?,
                    audio_get_track: symbol(module, "libvlc_audio_get_track")?,
                    video_get_track: symbol(module, "libvlc_video_get_track")?,
                    audio_set_track: symbol(module, "libvlc_audio_set_track")?,
                    audio_track_description: symbol(module, "libvlc_audio_get_track_description")?,
                    get_spu: symbol(module, "libvlc_video_get_spu")?,
                    set_spu: symbol(module, "libvlc_video_set_spu")?,
                    spu_description: symbol(module, "libvlc_video_get_spu_description")?,
                    spu_count: symbol(module, "libvlc_video_get_spu_count")?,
                    track_description_release: symbol(
                        module,
                        "libvlc_track_description_list_release",
                    )?,
                    add_slave: symbol(module, "libvlc_media_player_add_slave")?,
                    media_add_option: symbol(module, "libvlc_media_add_option")?,
                    media_parse_with_options: symbol(module, "libvlc_media_parse_with_options")?,
                    media_get_parsed_status: symbol(module, "libvlc_media_get_parsed_status")?,
                    media_get_duration: symbol(module, "libvlc_media_get_duration")?,
                    media_tracks_get: symbol(module, "libvlc_media_tracks_get")?,
                    media_tracks_release: symbol(module, "libvlc_media_tracks_release")?,
                    video_set_format_callbacks: symbol(
                        module,
                        "libvlc_video_set_format_callbacks",
                    )?,
                    video_set_callbacks: symbol(module, "libvlc_video_set_callbacks")?,
                },
                version,
            ))
        }
    }
}

// ───────────────────────── the player ─────────────────────────

/// The runtime directory this host was started with: the parent prepared it and set it in the
/// environment, so a host never searches for a VLC installation of its own.
pub(crate) struct RuntimeId {
    dir: PathBuf,
}

impl RuntimeId {
    fn from_env() -> Result<Self, String> {
        let Some(dir) = std::env::var_os("ARKE_VLC_RUNTIME") else {
            return Err("no video runtime was prepared for this build".into());
        };
        if dir.is_empty() {
            return Err("no video runtime was prepared for this build".into());
        }
        Ok(Self {
            dir: PathBuf::from(dir),
        })
    }
}

/// Callback state outlives synchronous stop AND player release. No UI calls here.
struct Shared {
    frames: MappedFrames,
    max: (u32, u32),
    width: AtomicU32,
    height: AtomicU32,
    generation: AtomicU64,
    seek_epoch: AtomicU64,
    published: AtomicU64,
    display_callbacks: AtomicU64,
    published_frames: AtomicU64,
    discarded_frames: AtomicU64,
    /// Sampled playback position only; stable vmem supplies no frame PTS.
    playback_position_ms: AtomicU64,
    changed: AtomicBool,
    failed: AtomicBool,
    output_error: Mutex<Option<String>>,
    stopping: AtomicBool,
    /// Initialized before callbacks are registered, immutable thereafter.
    source: Option<GeometrySource>,
    // Stable addresses are handed to VLC; retired formats are reclaimed on the next setup,
    // or after player release during teardown.
    #[allow(
        clippy::vec_box,
        reason = "libVLC keeps a raw pointer to each Output for the format's whole life"
    )]
    outputs: Mutex<Vec<Box<Output>>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        // Outstanding pictures release their writer leases while the mapping is still live.
        self.outputs.get_mut().clear();
    }
}

struct GeometrySource {
    lib: &'static Lib,
    media: Raw,
    mp: Raw,
}

impl Shared {
    const fn new(frames: MappedFrames, max: (u32, u32)) -> Self {
        Self {
            frames,
            max,
            width: AtomicU32::new(0),
            height: AtomicU32::new(0),
            generation: AtomicU64::new(0),
            seek_epoch: AtomicU64::new(0),
            published: AtomicU64::new(0),
            display_callbacks: AtomicU64::new(0),
            published_frames: AtomicU64::new(0),
            discarded_frames: AtomicU64::new(0),
            playback_position_ms: AtomicU64::new(0),
            changed: AtomicBool::new(true),
            failed: AtomicBool::new(false),
            output_error: Mutex::new(None),
            stopping: AtomicBool::new(false),
            source: None,
            outputs: Mutex::new(Vec::new()),
        }
    }

    fn fail_output(&self, reason: impl Into<String>) {
        self.output_error
            .lock()
            .get_or_insert_with(|| reason.into());
        self.stopping.store(true, Ordering::Release);
    }
}

/// One opened file, playing until dropped. Used only from the host's main thread; the library
/// itself runs the decoder and output threads.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about the session: parsed, ready, playing, ended"
)]
pub(crate) struct Player {
    lib: &'static Lib,
    instance: *mut c_void,
    /// The engine's media player object.
    mp: *mut c_void,
    media: *mut c_void,
    attached_events: Vec<c_int>,
    shared: Box<Shared>,
    /// Set once `Ready` was sent.
    ready: bool,
    /// True once parsing the media finished (its duration and track sizes are then known without
    /// decoding a single frame, which is what keeps a resumed video from showing its first frame).
    parsed: bool,
    /// The last state and speed sent, so only real changes reach the UI.
    playing: bool,
    ended: bool,
    sent_rate: f32,
    sent_frame: u64,
    sent_tracks: Option<(Vec<Track>, Vec<Track>)>,
    track_revision: u64,
    /// A track error waiting for the pump loop to report it (callbacks never emit).
    track_error: Option<(TrackKind, String)>,
    /// An external subtitle was handed to the engine and is waiting to see whether it actually
    /// produced a track. `add_slave` returning success only means the engine took the request: a
    /// file that is not a subtitle produces no track at all, and the user must be told instead of
    /// the menu silently doing nothing.
    pending_attach: Option<(u32, Instant)>,
    /// The speed asked for (the open options, a `SetRate`); the engine may correct it.
    requested_rate: f32,
    /// The subtitle the user asked for. `Some(-1)` is "off", `Some(-2)` an attached file; both
    /// outrank the sidecars found next to the video.
    subtitle_intent: Option<i32>,
    /// Sidecars discovered next to the video, in precedence order. Attached only after the
    /// engine's embedded streams have settled, so their baseline count is not confused with an
    /// external file that produced no track.
    sidecars: Vec<PathBuf>,
    /// The sidecars were offered (or a user choice outranked them).
    sidecars_settled: bool,
    last_state: Instant,
    /// The file has a picture track (an audio-only file never produces output callbacks).
    video_expected: bool,
    /// When the engine was told to start; bounds the wait for an unknown picture size.
    opened_at: Instant,
    /// Playing (or seeking) with no output callback yet, since when; `Seek` restarts it.
    silent_since: Option<Instant>,
}

impl Player {
    /// Opens `path` and starts filling the shared frame ring from the private runtime the
    /// application prepared.
    #[allow(
        clippy::too_many_lines,
        reason = "the engine's one construction path: runtime, instance, picture output, events and                   the opening state, in the order libVLC requires"
    )]
    #[allow(
        clippy::too_many_arguments,
        reason = "the open state of one media, passed once from the host"
    )]
    pub(crate) fn open(
        path: &Path,
        max_w: u32,
        max_h: u32,
        rate: f64,
        volume: f32,
        muted: bool,
        frames: MappedFrames,
        expected_version: &str,
    ) -> Result<Self, String> {
        let runtime = RuntimeId::from_env()?;
        let (lib, version) = Lib::load(&runtime.dir)?;
        if !expected_version.is_empty() && !version.starts_with(expected_version.trim_end()) {
            return Err(format!(
                "the video runtime is {version}, but this build prepared {expected_version}"
            ));
        }
        log::info!(
            "video runtime {version} loaded from {}",
            runtime.dir.display()
        );
        // Keep the DLL and function table alive for every outstanding callback.
        let lib: &'static Lib = Box::leak(Box::new(lib));
        Self::open_with_lib(path, max_w, max_h, rate, volume, muted, frames, lib)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the engine's one construction path: media, picture output, events, opening state"
    )]
    fn open_with_lib(
        path: &Path,
        max_w: u32,
        max_h: u32,
        rate: f64,
        volume: f32,
        muted: bool,
        frames: MappedFrames,
        lib: &'static Lib,
    ) -> Result<Self, String> {
        // Isolation: no user VLC configuration, no plugin cache, no automatic subtitle discovery
        // (the sidecars Arke offers are attached explicitly), no title overlay over the picture,
        // and no separate video window.
        let args = [
            "--ignore-config",
            "--no-plugins-cache",
            "--no-video-title-show",
            "--no-sub-autodetect-file",
            "--intf=dummy",
            "--no-embedded-video",
            "--no-video-deco",
        ];
        let args: Vec<CString> = args
            .iter()
            // A fixed option written above: none of them can hold a NUL.
            .filter_map(|a| CString::new(*a).ok())
            .collect();
        let mut pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        pointers.push(std::ptr::null());
        let count = c_int::try_from(pointers.len().saturating_sub(1)).unwrap_or(c_int::MAX);
        // SAFETY: `pointers` holds `count` live C strings and then a null, which is what
        // `libvlc_new` reads; the strings outlive the call.
        let instance = unsafe { (lib.instance_new)(count, pointers.as_ptr()) };
        if instance.is_null() {
            return Err("the video runtime can't start".into());
        }

        let shared = Box::new(Shared::new(frames, (max_w, max_h)));

        let mut player = Self {
            lib,
            instance,
            mp: std::ptr::null_mut(),
            media: std::ptr::null_mut(),
            attached_events: Vec::new(),
            shared,
            ready: false,
            parsed: false,
            playing: false,
            ended: false,
            sent_rate: rate as f32,
            sent_frame: 0,
            sent_tracks: None,
            track_revision: 0,
            track_error: None,
            pending_attach: None,
            requested_rate: rate as f32,
            subtitle_intent: None,
            sidecars: Vec::new(),
            sidecars_settled: false,
            last_state: Instant::now(),
            video_expected: false,
            opened_at: Instant::now(),
            silent_since: None,
        };

        let shared_ptr: *mut Shared = (&raw mut *player.shared).cast();
        // SAFETY: every pointer below is created and owned by this player, and `shared_ptr` points
        // at a boxed value that outlives the player.
        unsafe {
            let (as_uri, media_spec) = engine_media(path);
            log::info!(
                "video media {}{}",
                if as_uri { "uri " } else { "path " },
                media_spec
            );
            let path_c = CString::new(media_spec.as_bytes())
                .map_err(|e| format!("the file name can't be used: {e}"))?;
            // SAFETY: a NUL-terminated UTF-8 path/URI that libVLC copies.
            let media = if as_uri {
                (lib.media_new_location)(instance, path_c.as_ptr())
            } else {
                (lib.media_new_path)(instance, path_c.as_ptr())
            };
            if media.is_null() {
                return Err("the video can't be opened".into());
            }
            // `start-paused` is what "open still" means here: the engine opens the input, decodes
            // the first picture (so the vout size is known and `Ready` can carry it) and holds it,
            // instead of racing ahead with sound while Quick Look decides where to resume.
            if let Ok(option) = CString::new(":start-paused") {
                (lib.media_add_option)(media, option.as_ptr());
            }
            player.media = media;
            let mp = (lib.player_new)(media);
            if mp.is_null() {
                return Err("the video engine can't start".into());
            }
            player.mp = mp;
            player.shared.source = Some(GeometrySource { lib, media, mp });

            // The picture goes straight into the shared ring: libVLC's output thread writes a
            // slot, its display callback publishes it.
            (lib.video_set_format_callbacks)(mp, Some(vmem_setup), Some(vmem_cleanup));
            (lib.video_set_callbacks)(
                mp,
                Some(vmem_lock),
                Some(vmem_unlock),
                Some(vmem_display),
                shared_ptr.cast(),
            );

            let manager = (lib.event_manager)(mp);
            if manager.is_null() {
                return Err("the video event manager is unavailable".into());
            }
            for event in [
                EV_PLAYING,
                EV_PAUSED,
                EV_STOPPED,
                EV_END_REACHED,
                EV_ERROR,
                EV_LENGTH_CHANGED,
                EV_ES_ADDED,
                EV_ES_DELETED,
                EV_ES_SELECTED,
            ] {
                if (lib.event_attach)(manager, event, Some(on_event), shared_ptr.cast()) != 0 {
                    return Err(format!("the video event {event:#x} could not be attached"));
                }
                player.attached_events.push(event);
            }

            (lib.audio_set_volume)(
                mp,
                (f64::from(volume.clamp(0., 1.)) * 100.).round() as c_int,
            );
            (lib.audio_set_mute)(mp, c_int::from(muted));
            // A speed set now would be reset by the load; `start` applies it instead.
        }
        player.sidecars = crate::video_host::sidecar_subtitles(path);
        Ok(player)
    }

    /// Applies the opening state: the speed first (loading resets it), then the sidecars found
    /// next to the video, then playback — held at the first picture by `start-paused`, and running
    /// when `autoplay` asks for it.
    pub(crate) fn start(&mut self, autoplay: bool) {
        self.begin_parse();
        // SAFETY: the player is live for as long as `self`.
        unsafe {
            if let Err(e) = self.set_rate(self.requested_rate) {
                log::info!("the video plays at the engine's own speed: {e}");
            }
            // Even a still open runs the engine: the first picture is what `Ready` and the stage
            // size come from. `:start-paused` keeps it there; `autoplay` lets it go on.
            (self.lib.player_play)(self.mp);
            if !autoplay {
                (self.lib.player_set_pause)(self.mp, 1);
            }
        }
    }

    /// Offers the adjacent sidecars once playback has started and the embedded streams have been
    /// announced, so a file that produces no track stands alone against a settled baseline
    /// instead of hiding behind unrelated embedded growth.
    fn offer_sidecars(&mut self) {
        if self.sidecars_settled {
            return;
        }
        if self.subtitle_intent.is_some() {
            self.sidecars_settled = true;
            return;
        }
        if self.position() < 100 {
            return;
        }
        self.sidecars_settled = true;
        for sidecar in std::mem::take(&mut self.sidecars) {
            // Precedence: the first sidecar that loads wins, ASS before SRT (list order), unless
            // the user chooses one meanwhile. The intent is set only once the engine confirms the
            // track, so a file that turns out not to be a subtitle doesn't block a later choice.
            match self.attach(&sidecar, true) {
                Ok(()) => break,
                Err(e) => log::info!("subtitle {} not loaded: {e}", sidecar.display()),
            }
        }
    }

    pub(crate) fn command(&mut self, command: Command) {
        match command {
            Command::Open { .. } | Command::Close => {}
            Command::Play => {
                // SAFETY: live player; a failure leaves playback as it was.
                unsafe {
                    let _ = (self.lib.player_play)(self.mp);
                }
            }
            Command::Pause => {
                // SAFETY: as above.
                unsafe { (self.lib.player_set_pause)(self.mp, 1) };
            }
            Command::NextFrame => {
                // SAFETY: as above; libVLC 3 shows the next frame while the player is paused.
                unsafe { (self.lib.player_next_frame)(self.mp) };
            }
            Command::Seek { position_ms } => {
                self.silent_since = None;
                self.shared.seek_epoch.fetch_add(1, Ordering::AcqRel);
                let position = i64::try_from(position_ms).unwrap_or(i64::MAX);
                // SAFETY: live player. A stream that can't seek keeps its position, which the next
                // `State` shows.
                unsafe { (self.lib.player_set_time)(self.mp, position) };
            }
            Command::SetVolume { volume } => {
                // SAFETY: as above.
                unsafe {
                    (self.lib.audio_set_volume)(
                        self.mp,
                        (f64::from(volume.clamp(0., 1.)) * 100.).round() as c_int,
                    )
                };
            }
            Command::SetMuted { muted } => {
                // SAFETY: as above.
                unsafe { (self.lib.audio_set_mute)(self.mp, c_int::from(muted)) };
            }
            Command::SetRate { rate } => {
                self.requested_rate = rate as f32;
                // SAFETY: as above; the engine's own report is what the UI shows.
                unsafe {
                    let _ = self.set_rate(self.requested_rate);
                }
            }
            Command::SelectAudio { id } => {
                // SAFETY: the id is engine-scoped and may be gone; a rejected selection keeps the
                // current track, and the next snapshot says so.
                let rc = unsafe { (self.lib.audio_set_track)(self.mp, id as c_int) };
                if rc != 0 {
                    self.track_error =
                        Some((TrackKind::Audio, "that audio track is not available".into()));
                }
                self.mark_changed();
            }
            Command::SelectSubtitle { id } => {
                self.subtitle_intent = Some(id as c_int);
                // A user choice outranks a not-yet-confirmed sidecar attach; otherwise the late
                // confirmation would silently override "Off" (or a manual pick).
                self.pending_attach = None;
                self.sidecars_settled = true;
                // SAFETY: as above; -1 is "off".
                let rc = unsafe { (self.lib.set_spu)(self.mp, id as c_int) };
                if rc != 0 {
                    self.track_error =
                        Some((TrackKind::Subtitle, "that subtitle is not available".into()));
                }
                self.mark_changed();
            }
            Command::AttachSubtitle { path } => {
                self.pending_attach = None;
                self.sidecars_settled = true;
                if let Err(reason) = self.attach(&path, true) {
                    // The engine refused it outright: nothing changed.
                    self.track_error = Some((TrackKind::Subtitle, reason));
                }
            }
        }
    }

    /// Adds an external subtitle to the running media, the way VLC's own "Load subtitle file"
    /// does. `select` asks the engine to switch to it.
    fn attach(&mut self, path: &Path, select: bool) -> Result<(), String> {
        let uri = CString::new(file_uri(path))
            .map_err(|e| format!("the subtitle's path can't be used: {e}"))?;
        let before = self.subtitle_tracks();
        // SAFETY: the player is live; the engine takes its own copy of the URI. Its return code
        // only says the request was taken — `pump` waits for the track to appear.
        let rc = unsafe { (self.lib.add_slave)(self.mp, SLAVE_SUBTITLE, uri.as_ptr(), select) };
        if rc != 0 {
            return Err(format!("{} is not a usable subtitle file", path.display()));
        }
        self.pending_attach = Some((before, Instant::now()));
        self.mark_changed();
        Ok(())
    }

    /// How many subtitle tracks the engine has (its own "Disable" row is not a track).
    fn subtitle_tracks(&self) -> u32 {
        // SAFETY: the player is live while a command runs.
        unsafe { u32::try_from((self.lib.spu_count)(self.mp)).unwrap_or(0) }
    }

    fn mark_changed(&self) {
        self.shared.changed.store(true, Ordering::Release);
    }

    /// Sets the speed, in the units the UI uses (1 = normal).
    ///
    /// # Safety
    /// The player must be live.
    unsafe fn set_rate(&self, rate: f32) -> Result<(), String> {
        // SAFETY: guaranteed by the caller.
        let rc = unsafe { (self.lib.player_set_rate)(self.mp, rate) };
        if rc != 0 {
            return Err(format!("the engine refused {rate:.2}x"));
        }
        Ok(())
    }

    /// The engine's own speed report.
    ///
    /// # Safety
    /// The player must be live.
    unsafe fn rate(&self) -> f32 {
        // SAFETY: guaranteed by the caller.
        unsafe { (self.lib.player_get_rate)(self.mp) }
    }

    /// Starts parsing the media, without playing it: the duration, the picture size and whether
    /// there is sound are known from the file's own headers, so `Ready` arrives before the first
    /// frame and a resumed video never flashes its opening. A slow share is parsed in the
    /// background; the open watchdog still bounds the whole thing.
    fn begin_parse(&mut self) {
        if self.parsed || self.media.is_null() {
            return;
        }
        // SAFETY: the media is live and not yet played; `PARSE_LOCAL` keeps it to this machine and
        // the timeout only bounds the parse, not a network fetch.
        let rc = unsafe { (self.lib.media_parse_with_options)(self.media, PARSE_LOCAL, 4000) };
        if rc != 0 {
            log::info!("the video's metadata can't be parsed in the background");
        }
    }

    /// The media's duration and picture size, once they are known: this is what `Ready` waits for.
    pub(crate) fn metadata(&mut self) -> Option<Event> {
        if self.ready {
            return None;
        }
        // SAFETY: the media and the player are live.
        let status = if self.media.is_null() {
            PARSED_DONE
        } else {
            // SAFETY: as above.
            unsafe { (self.lib.media_get_parsed_status)(self.media) }
        };
        if status == PARSED_DONE && !self.parsed {
            self.parsed = true;
        }
        // Both sources are real: the parser knows the picture size before a frame exists, the vout
        // knows it once the engine decoded one. Whichever came first answers `Ready`, so a video
        // starts as soon as either is known; a file whose parser gives up on the container still
        // reports through the picture it is holding.
        let (parsed_w, parsed_h, parsed_audio, parsed_video, parsed_frame_ms) = if self.parsed {
            self.parsed_geometry()
        } else {
            (0, 0, false, false, None)
        };
        let (vout_w, vout_h) = (
            self.shared.width.load(Ordering::Acquire),
            self.shared.height.load(Ordering::Acquire),
        );
        // SAFETY: the player is live.
        let audio_tracks = unsafe { (self.lib.audio_track_count)(self.mp) };
        let has_audio = parsed_audio || audio_tracks > 0;
        let (width, height) = if parsed_w > 0 {
            (parsed_w, parsed_h)
        } else {
            (vout_w, vout_h)
        };
        // SAFETY: the player is live.
        let length = if self.parsed && !self.media.is_null() {
            // SAFETY: as above.
            unsafe { (self.lib.media_get_duration)(self.media) }
        } else {
            // SAFETY: as above.
            unsafe { (self.lib.player_get_length)(self.mp) }
        };
        if width == 0 || height == 0 {
            // A file with a picture track briefly waits for the size the engine is actually
            // producing (some containers hand no dimensions to the parser). Sound alone is
            // playable at once, and a picture that still has no size after the bounded wait is
            // reported sizeless so the app can proceed to Play — the output configures there.
            let audio_only = self.parsed && !parsed_video && has_audio;
            if !audio_only && self.opened_at.elapsed() < VIDEO_SIZE_WAIT {
                return None;
            }
        }
        if self.parsed && width == 0 && !has_audio && length <= 0 {
            // Parsed, and nothing in it is playable (a truncated or junk container): say so
            // instead of reporting an empty session that plays nothing forever. Before the
            // parse finishes, a slow file keeps waiting (the app's own watchdog bounds that).
            self.shared.fail_output("the file has no playable streams");
            return None;
        }
        self.ready = true;
        self.video_expected = width > 0 || parsed_video;
        // The track's own frame rate answers frame stepping; the running engine's is the
        // fallback (a container the parser gave up on), and 30 fps the last one.
        let frame_ms = parsed_frame_ms
            .or_else(|| {
                // SAFETY: the player is live.
                let fps = unsafe { (self.lib.player_get_fps)(self.mp) };
                (fps.is_finite() && fps > 0.)
                    .then(|| (1000. / f64::from(fps)).round().clamp(1., 1000.) as u32)
            })
            .unwrap_or(33);
        Some(Event::Ready {
            duration_ms: u64::try_from(length).unwrap_or(0),
            width,
            height,
            has_audio,
            frame_ms,
        })
    }

    fn parsed_geometry(&self) -> (u32, u32, bool, bool, Option<u32>) {
        let (video, audio, video_present) = self
            .shared
            .source
            .as_ref()
            .map_or((None, false, false), GeometrySource::read);
        let frame_ms = video.and_then(VisibleGeometry::frame_ms);
        let (w, h) = video.and_then(|v| v.display_size().ok()).unwrap_or((0, 0));
        (w, h, audio, video_present, frame_ms)
    }

    pub(crate) fn pump(&mut self, emit: &mut dyn FnMut(Event)) {
        // This is a playback-position sample, not the displayed picture's PTS.
        let now = self.position();
        self.shared
            .playback_position_ms
            .store(now, Ordering::Relaxed);
        let output_error = self.shared.output_error.lock().take();
        if let Some(reason) = output_error {
            emit(Event::Error { reason });
            return;
        }
        if self.shared.failed.swap(false, Ordering::AcqRel) {
            emit(Event::Error {
                reason: "the video can't be decoded".into(),
            });
            return;
        }

        // A newly published frame. The UI reads the newest slot, so one notice per pump is enough
        // however many frames the output thread published in between.
        let published = self.shared.published.load(Ordering::Acquire);
        if published > self.sent_frame && self.shared.frames.request_notification() {
            self.sent_frame = published;
            emit(Event::Frame {
                seq: published,
                position_ms: now,
            });
        }

        // SAFETY: the player is live for as long as `self`.
        unsafe {
            let playing = (self.lib.player_is_playing)(self.mp) != 0;
            let ended = (self.lib.player_get_state)(self.mp) == STATE_ENDED;
            let due = playing != self.playing
                || ended != self.ended
                || self.last_state.elapsed() >= STATE;
            if due {
                self.playing = playing;
                self.ended = ended;
                self.last_state = Instant::now();
                emit(Event::State {
                    playing,
                    ended,
                    position_ms: self.position(),
                });
            }
            let rate = self.rate();
            if (rate - self.sent_rate).abs() > RATE_EPS {
                self.sent_rate = rate;
                emit(Event::Rate {
                    rate: f64::from(rate),
                });
            }

            let displays = self.shared.display_callbacks.load(Ordering::Relaxed);
            if displays > 0 {
                self.silent_since = None;
            } else if self.ready && self.video_expected {
                let since = *self.silent_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= SILENT_LIMIT {
                    emit(Event::Error {
                        reason: "the video engine produced no picture".into(),
                    });
                    return;
                }
            }
        }

        // An attached subtitle is only real once the engine has a track for it. `add_slave`'s
        // success means "request taken": a file that is not a subtitle yields no track, and then
        // the user gets the notice (and keeps the subtitle they had).
        if let Some((before, at)) = self.pending_attach {
            let now = self.subtitle_tracks();
            if now > before {
                self.pending_attach = None;
                self.subtitle_intent = Some(-2);
                self.mark_changed();
            } else if at.elapsed() > Duration::from_millis(1500) {
                self.pending_attach = None;
                self.track_error = Some((
                    TrackKind::Subtitle,
                    "that file is not a subtitle the engine can use".into(),
                ));
            }
        }
        if self.shared.changed.swap(false, Ordering::AcqRel) {
            self.publish_tracks(emit);
        }
        self.offer_sidecars();
        if let Some((kind, reason)) = self.track_error.take() {
            emit(Event::TrackError { kind, reason });
        }
    }

    pub(crate) const fn idle(&self) -> Duration {
        if self.playing {
            POLL_PLAYING
        } else {
            POLL_IDLE
        }
    }

    fn position(&self) -> u64 {
        // SAFETY: the player is live.
        u64::try_from(unsafe { (self.lib.player_get_time)(self.mp) }).unwrap_or(0)
    }

    /// Publishes the engine's current audio and subtitle tracks with the selections it reports.
    fn publish_tracks(&mut self, emit: &mut dyn FnMut(Event)) {
        // SAFETY: the player is live; each description list is released inside `track_list`.
        let (audio, subtitles) = unsafe {
            (
                track_list(
                    (self.lib.audio_track_description)(self.mp),
                    (self.lib.audio_get_track)(self.mp),
                    self.lib.track_description_release,
                ),
                track_list(
                    (self.lib.spu_description)(self.mp),
                    (self.lib.get_spu)(self.mp),
                    self.lib.track_description_release,
                ),
            )
        };
        if self.sent_tracks.as_ref() == Some(&(audio.clone(), subtitles.clone())) {
            return;
        }
        self.sent_tracks = Some((audio.clone(), subtitles.clone()));
        emit(Event::Tracks {
            revision: self.track_revision,
            audio,
            subtitles,
        });
        self.track_revision += 1;
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        // SAFETY: each non-null pointer has exactly this owner, including partial construction.
        // Shared state and output buffers remain alive through stop AND player release.
        unsafe {
            if !self.mp.is_null() {
                (self.lib.player_stop)(self.mp);
                let manager = (self.lib.event_manager)(self.mp);
                let shared: *mut Shared = (&raw mut *self.shared).cast();
                for event in self.attached_events.drain(..) {
                    (self.lib.event_detach)(manager, event, Some(on_event), shared.cast());
                }
                (self.lib.player_release)(self.mp);
            }
            if !self.media.is_null() {
                (self.lib.media_release)(self.media);
            }
            if !self.instance.is_null() {
                (self.lib.instance_release)(self.instance);
            }
        }
    }
}

/// Walks a libVLC track-description list into the wire type. The engine's `-1` row is its own
/// "Disable"; the UI draws its own, so it is dropped. A list that is empty (or only "Disable")
/// means the media has no track of that kind.
///
/// # Safety
/// `head` must be a list owned by the calling player, or null; it is released here.
unsafe fn track_list(
    head: *mut TrackDescription,
    selected: c_int,
    release: FnTrackDescriptionRelease,
) -> Vec<Track> {
    let mut tracks = Vec::new();
    let mut node = head;
    while !node.is_null() {
        // SAFETY: libVLC owns the list; each node is valid until the list is released.
        let (id, name, next) = unsafe {
            let n = &*node;
            (
                n.id,
                if n.name.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(n.name).to_string_lossy().into_owned()
                },
                n.next,
            )
        };
        if id >= 0 {
            tracks.push(Track {
                id: i64::from(id),
                name,
                selected: id == selected,
            });
        }
        node = next;
    }
    if !head.is_null() {
        // SAFETY: `head` came from a description getter and is not used again.
        unsafe { release(head) };
    }
    tracks
}

/// libVLC's event callback: records what happened. It never calls back into the engine and never
/// emits to the UI; the pump loop publishes the facts.
unsafe extern "C" fn on_event(event: *const c_void, opaque: *mut c_void) {
    /// The first field of `libvlc_event_t`.
    #[repr(C)]
    struct EventHeader {
        kind: c_int,
    }
    // SAFETY: `opaque` is the `Shared` the player attached; the event points at a
    // `libvlc_event_t` whose first field is its type.
    let shared = unsafe { &*opaque.cast::<Shared>() };
    // SAFETY: libVLC passes the `libvlc_event_t` it documents; its first field is the type.
    let kind = unsafe { (*event.cast::<EventHeader>()).kind };
    match kind {
        EV_ERROR => shared.failed.store(true, Ordering::Release),
        EV_ES_ADDED | EV_ES_DELETED | EV_ES_SELECTED | EV_LENGTH_CHANGED => {
            shared.changed.store(true, Ordering::Release);
        }
        _ => {}
    }
}

// ───────────────────────── vmem: libVLC draws into the frame ring ─────────────────────────

impl GeometrySource {
    /// The selected track's visible geometry (when the description carries it), whether there is
    /// audio, and whether any picture track exists at all.
    fn read(&self) -> (Option<VisibleGeometry>, bool, bool) {
        let mut tracks = std::ptr::null_mut();
        // SAFETY: media/player remain live until all output callbacks retire.
        let (count, selected) = unsafe {
            (
                (self.lib.media_tracks_get)(self.media, &raw mut tracks),
                (self.lib.video_get_track)(self.mp),
            )
        };
        if tracks.is_null() {
            return (None, false, false);
        }
        let mut videos = Vec::new();
        let mut audio = false;
        for i in 0..count as usize {
            // SAFETY: the returned list and video detail remain owned by VLC until release.
            unsafe {
                let Some(track) = (*tracks.add(i)).as_ref() else {
                    continue;
                };
                audio |= track.track_type == 0;
                if track.track_type != TRACK_VIDEO || track.detail.is_null() {
                    continue;
                }
                let video = &*track.detail.cast::<VideoTrackHead>();
                videos.push((
                    track.id,
                    VisibleGeometry {
                        width: video.width,
                        height: video.height,
                        sar_num: video.sar_num,
                        sar_den: video.sar_den,
                        orientation: video.orientation,
                        frame_rate_num: video.frame_rate_num,
                        frame_rate_den: video.frame_rate_den,
                    },
                ));
            }
        }
        // SAFETY: matching release of the list above, after copying its values.
        unsafe { (self.lib.media_tracks_release)(tracks, count) };
        let video = videos
            .iter()
            .find(|(id, _)| *id == selected)
            .map(|(_, v)| *v)
            .or_else(|| {
                if selected == -1 && videos.len() == 1 {
                    Some(videos[0].1)
                } else {
                    None
                }
            });
        (video, audio, !videos.is_empty())
    }
}

fn output_layout(
    source: VisibleGeometry,
    max: (u32, u32),
    generation: u64,
) -> Result<FrameLayout, &'static str> {
    let (w, h) = source.display_size()?;
    let (w, h) = crate::video_host::fit_size(w, h, max.0, max.1);
    FrameLayout::new(w, h, generation)
}

struct AlignedBuffer {
    ptr: *mut u8,
    allocation: std::alloc::Layout,
}

impl AlignedBuffer {
    fn new(bytes: usize) -> Result<Self, &'static str> {
        let Ok(allocation) = std::alloc::Layout::from_size_align(bytes, 32) else {
            return Err("invalid discard allocation");
        };
        // SAFETY: allocation is nonzero and retained for the matching deallocation.
        let ptr = unsafe { std::alloc::alloc_zeroed(allocation) };
        if ptr.is_null() {
            return Err("no memory for video discard buffer");
        }
        Ok(Self { ptr, allocation })
    }
}

impl Drop for AlignedBuffer {
    fn drop(&mut self) {
        // SAFETY: original allocation, freed only after output retirement.
        unsafe { std::alloc::dealloc(self.ptr, self.allocation) };
    }
}

/// One immutable format, not a global mutable layout shared by old and new pictures.
struct Output {
    shared: *const Shared,
    layout: FrameLayout,
    discard: AlignedBuffer,
    picture: Mutex<Option<Box<Picture>>>,
    retired: AtomicBool,
}

struct Picture {
    shared: *const Shared,
    layout: FrameLayout,
    seek_epoch: u64,
    slot: Option<usize>,
}

impl Drop for Picture {
    fn drop(&mut self) {
        if let Some(slot) = self.slot.take() {
            // SAFETY: Shared outlives every Output and its outstanding picture.
            unsafe { &*self.shared }.frames.cancel_write(slot);
        }
    }
}

impl Output {
    fn new(shared: &Shared, layout: FrameLayout) -> Result<Box<Self>, &'static str> {
        Ok(Box::new(Self {
            shared,
            layout,
            discard: AlignedBuffer::new(layout.byte_len()?)?,
            picture: Mutex::new(None),
            retired: AtomicBool::new(false),
        }))
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the output list lock must cover the retire-and-push pair"
)]
unsafe extern "C" fn vmem_setup(
    opaque: *mut Raw,
    chroma: *mut c_char,
    width: *mut c_uint,
    height: *mut c_uint,
    pitches: *mut c_uint,
    lines: *mut c_uint,
) -> c_uint {
    // SAFETY: VLC provides the registration opaque and live out-parameters for setup.
    unsafe {
        let shared = &*(*opaque).cast::<Shared>();
        if shared.stopping.load(Ordering::Acquire) {
            return 0;
        }
        let coded = (*width, *height);
        // The track description carries the visible geometry when the container provides it.
        // Some containers (MPEG program streams, ASF) hand the parser no dimensions at all, and
        // during playback the track list may report zeroed or out-of-range fields; the picture
        // the decoder actually asks to produce is then the only reliable size, and refusing it
        // would make the decoder fail every buffer request.
        let track = shared.source.as_ref().and_then(|source| source.read().0);
        let source = match track {
            Some(track) if track.display_size().is_ok() => track,
            _ => {
                if coded.0 < 2 || coded.1 < 2 || coded.0 > 8192 || coded.1 > 8192 {
                    shared.fail_output("the decoder's picture size is unusable");
                    return 0;
                }
                log::info!(
                    "video format generation={}: no usable track geometry, using the decoder's {}x{}",
                    shared.generation.load(Ordering::Acquire) + 1,
                    coded.0,
                    coded.1
                );
                VisibleGeometry {
                    width: coded.0,
                    height: coded.1,
                    sar_num: 1,
                    sar_den: 1,
                    orientation: 0,
                    frame_rate_num: 0,
                    frame_rate_den: 0,
                }
            }
        };
        let generation = shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let output = output_layout(source, shared.max, generation)
            .and_then(|layout| Output::new(shared, layout));
        let mut output = match output {
            Ok(output) => output,
            Err(reason) => {
                shared.fail_output(reason);
                return 0;
            }
        };
        let layout = output.layout;
        log::info!(
            "video format generation={generation}: selected={source:?}, rotated coded input={}x{}, visible output={}x{}, pitch={}, storage lines={}, stage={:?}",
            *width,
            *height,
            layout.width,
            layout.height,
            layout.stride,
            layout.lines,
            shared.max
        );
        // vmem.c (3.0.24) uses these dimensions for its actual conversion output and
        // sets its visible rectangle to them. Padding belongs ONLY in pitch/lines.
        *width = layout.width;
        *height = layout.height;
        *pitches = layout.stride;
        *lines = layout.lines;
        std::ptr::copy_nonoverlapping(b"RV32".as_ptr().cast::<c_char>(), chroma, 4);
        *opaque = (&raw mut *output).cast();
        let mut outputs = shared.outputs.lock();
        outputs.retain(|old| !old.retired.load(Ordering::Acquire));
        outputs.push(output);
        shared.width.store(layout.width, Ordering::Release);
        shared.height.store(layout.height, Ordering::Release);
        1
    }
}

unsafe extern "C" fn vmem_cleanup(opaque: Raw) {
    // SAFETY: cleanup retires this output, not Shared or a newly configured output.
    let output = unsafe { &*opaque.cast::<Output>() };
    output.retired.store(true, Ordering::Release);
}

unsafe extern "C" fn vmem_lock(opaque: Raw, planes: *mut Raw) -> Raw {
    // SAFETY: setup owns Output through cleanup/teardown; VLC serializes Prepare/Display
    // per output (3.0.24 vmem.c uses one pic_opaque). A new Prepare retires any undisplayed copy.
    unsafe {
        let output = &*opaque.cast::<Output>();
        let shared = &*output.shared;
        let mut current = output.picture.lock();
        current.take();
        let slot = if shared.stopping.load(Ordering::Acquire) {
            None
        } else {
            shared.frames.try_write()
        };
        *planes = slot
            .map_or(output.discard.ptr, |slot| shared.frames.slot_data(slot))
            .cast();
        let mut picture = Box::new(Picture {
            shared: output.shared,
            layout: output.layout,
            seek_epoch: shared.seek_epoch.load(Ordering::Acquire),
            slot,
        });
        let id = (&raw mut *picture).cast();
        *current = Some(picture);
        id
    }
}

const unsafe extern "C" fn vmem_unlock(_opaque: Raw, _picture: Raw, _planes: *const Raw) {}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the picture lock must cover validation, publication and the take below"
)]
unsafe extern "C" fn vmem_display(opaque: Raw, picture: Raw) {
    // SAFETY: VLC passes the exact id returned by this output's lock, after writing finishes.
    unsafe {
        let output = &*opaque.cast::<Output>();
        let shared = &*output.shared;
        let callbacks = shared.display_callbacks.fetch_add(1, Ordering::Relaxed) + 1;
        let mut current = output.picture.lock();
        let Some(owned) = current.as_mut() else {
            shared.fail_output("display without a locked picture");
            return;
        };
        if !std::ptr::eq((&raw const **owned).cast::<c_void>(), picture.cast_const()) {
            shared.fail_output("display picture identity mismatch");
            return;
        }
        let valid = !shared.stopping.load(Ordering::Acquire)
            && owned.layout.generation == shared.generation.load(Ordering::Acquire)
            && owned.seek_epoch == shared.seek_epoch.load(Ordering::Acquire);
        if valid && let Some(slot) = owned.slot {
            let position = shared.playback_position_ms.load(Ordering::Relaxed);
            match shared.frames.publish(slot, owned.layout, position) {
                Ok(seq) => {
                    owned.slot = None;
                    shared.published.fetch_max(seq, Ordering::Release);
                    shared.published_frames.fetch_add(1, Ordering::Relaxed);
                }
                Err(reason) => shared.fail_output(format!("video publication failed: {reason}")),
            }
        } else {
            shared.discarded_frames.fetch_add(1, Ordering::Relaxed);
        }
        current.take();
        if callbacks == 1 || callbacks.is_multiple_of(600) {
            log::info!(
                "video display callbacks={callbacks}, published={}, discarded={}, sampled playback position={} ms (not frame PTS)",
                shared.published_frames.load(Ordering::Relaxed),
                shared.discarded_frames.load(Ordering::Relaxed),
                shared.playback_position_ms.load(Ordering::Relaxed)
            );
        }
    }
}

/// How libVLC is handed a long (>240 chars) Windows path: its own 8.3 alias when the volume has
/// one (the exact path form proven for ordinary files), else a `file://` URI. The raw long path is
/// never used: the MRL parser truncates it or splits it at `?`.
fn engine_media(path: &Path) -> (bool, String) {
    let text = path.to_string_lossy();
    if text.chars().count() <= 240 {
        return (false, text.into_owned());
    }
    if let Some(short) = short_path(path)
        && short.chars().count() < text.chars().count()
    {
        return (false, short);
    }
    (true, file_uri(path))
}

/// The volume's 8.3 alias for `path`, assembled one component at a time. The whole-path API —
/// and every plain Win32 call — rejects paths past MAX_PATH unless the process is manifest
/// long-path-aware, while this walk only ever queries parents that already fit in the alias.
fn short_path(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    let text = path.to_string_lossy();
    let (mut short, rest) = if let Some(unc) = text.strip_prefix(r"\\") {
        let mut parts = unc.splitn(3, '\\');
        let server = parts.next()?;
        let share = parts.next()?;
        (format!(r"\\{server}\{share}"), parts.next().unwrap_or(""))
    } else if text.as_bytes().get(1) == Some(&b':') {
        (
            text.get(..2)?.to_string(),
            text[2..].trim_start_matches('\\'),
        )
    } else {
        return None;
    };
    if rest.is_empty() {
        return None;
    }
    for component in rest.split('\\') {
        let pattern = format!(r"{short}\{component}");
        let wide: Vec<u16> = std::ffi::OsStr::new(&pattern)
            .encode_wide()
            .chain([0])
            .collect();
        let mut data = WIN32_FIND_DATAW::default();
        // SAFETY: the pattern is NUL-terminated, the out-struct is local, and a returned handle is
        // closed right away.
        match unsafe { FindFirstFileW(windows::core::PCWSTR(wide.as_ptr()), &raw mut data) } {
            Ok(handle) => {
                // SAFETY: closing the search handle exactly once.
                unsafe {
                    let _ = FindClose(handle);
                }
                let length = data
                    .cAlternateFileName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(data.cAlternateFileName.len());
                let alias = String::from_utf16_lossy(&data.cAlternateFileName[..length]);
                short = if alias.is_empty() {
                    pattern
                } else {
                    format!(r"{short}\{alias}")
                };
            }
            // The component exists (the caller opened this media); a lookup failure leaves the
            // name as it is and the assembly continues at the next level.
            Err(_) => short = pattern,
        }
    }
    Some(short)
}

/// The URL form libVLC 3.x parses for a local file: non-ASCII characters stay raw (the engine
/// reads UTF-8), only the characters that break a URL are escaped.
pub(crate) fn file_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(text.len() + 8);
    out.push_str("file:///");
    for ch in text.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            ' ' => out.push_str("%20"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{:02X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Faults {
        stage: usize,
        attaches: usize,
        detached: Vec<c_int>,
        released: Vec<&'static str>,
        teardown_output: usize,
        teardown_picture: usize,
        teardown_plane: usize,
        playing: bool,
        position_ms: i64,
        spu: c_int,
    }
    thread_local! { static FAULTS: RefCell<Faults> = RefCell::new(Faults::default()); }

    fn pointer(stage: usize) -> Raw {
        FAULTS.with_borrow(|f| {
            if f.stage == stage {
                std::ptr::null_mut()
            } else {
                stage as Raw
            }
        })
    }
    unsafe extern "C" fn new_instance(_: c_int, _: *const *const c_char) -> Raw {
        pointer(1)
    }
    unsafe extern "C" fn new_media(_: Raw, _: *const c_char) -> Raw {
        pointer(2)
    }
    unsafe extern "C" fn new_player(_: Raw) -> Raw {
        pointer(3)
    }
    unsafe extern "C" fn manager(_: Raw) -> Raw {
        pointer(4)
    }
    unsafe extern "C" fn release_instance(_: Raw) {
        FAULTS.with_borrow_mut(|f| f.released.push("instance"));
    }
    unsafe extern "C" fn release_media(_: Raw) {
        FAULTS.with_borrow_mut(|f| f.released.push("media"));
    }
    unsafe extern "C" fn stop(_: Raw) {
        let output = FAULTS.with_borrow(|f| f.teardown_output) as Raw;
        if !output.is_null() {
            let mut plane = std::ptr::null_mut();
            // SAFETY: the test registers this live output and simulates a late native write.
            let picture = unsafe { vmem_lock(output, &mut plane) };
            assert!(!plane.is_null());
            assert_eq!(plane as usize % 32, 0);
            // SAFETY: successful setup reserved the backing even while stopping.
            unsafe { plane.cast::<u8>().write(0x42) };
            FAULTS.with_borrow_mut(|f| {
                f.teardown_picture = picture as usize;
                f.teardown_plane = plane as usize;
            });
        }
        FAULTS.with_borrow_mut(|f| f.released.push("stop returned"));
    }
    unsafe extern "C" fn release_player(_: Raw) {
        let (output, picture, plane) =
            FAULTS.with_borrow(|f| (f.teardown_output, f.teardown_picture, f.teardown_plane));
        if output != 0 {
            // SAFETY: buffers must survive the stop return until native player release finishes.
            unsafe {
                assert_eq!(*(plane as *const u8), 0x42);
                vmem_unlock(output as Raw, picture as Raw, std::ptr::null());
                vmem_display(output as Raw, picture as Raw);
                vmem_cleanup(output as Raw);
            }
        }
        FAULTS.with_borrow_mut(|f| f.released.push("player"));
    }
    unsafe extern "C" fn attach(_: Raw, _: c_int, _: Option<EventCallback>, _: Raw) -> c_int {
        FAULTS.with_borrow_mut(|f| {
            let stage = 5 + f.attaches;
            f.attaches += 1;
            if f.stage == stage { -1 } else { 0 }
        })
    }
    unsafe extern "C" fn detach(_: Raw, event: c_int, _: Option<EventCallback>, _: Raw) {
        FAULTS.with_borrow_mut(|f| f.detached.push(event));
    }
    unsafe extern "C" fn int(_: Raw) -> c_int {
        0
    }
    unsafe extern "C" fn is_playing(_: Raw) -> c_int {
        c_int::from(FAULTS.with_borrow(|f| f.playing))
    }
    unsafe extern "C" fn spu_count_fn(_: Raw) -> c_int {
        FAULTS.with_borrow(|f| f.spu)
    }
    unsafe extern "C" fn int_arg(_: Raw, _: c_int) -> c_int {
        0
    }
    unsafe extern "C" fn void_arg(_: Raw, _: c_int) {}
    unsafe extern "C" fn time(_: Raw) -> i64 {
        FAULTS.with_borrow(|f| f.position_ms)
    }
    unsafe extern "C" fn set_time(_: Raw, _: i64) {}
    unsafe extern "C" fn set_rate(_: Raw, _: f32) -> c_int {
        0
    }
    unsafe extern "C" fn rate(_: Raw) -> f32 {
        1.0
    }
    unsafe extern "C" fn next_frame(_: Raw) {}
    unsafe extern "C" fn fps(_: Raw) -> f32 {
        0.0
    }
    unsafe extern "C" fn description(_: Raw) -> *mut TrackDescription {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn release_description(_: *mut TrackDescription) {}
    unsafe extern "C" fn add_slave(_: Raw, _: c_int, _: *const c_char, _: bool) -> c_int {
        0
    }
    unsafe extern "C" fn option(_: Raw, _: *const c_char) {}
    unsafe extern "C" fn parse(_: Raw, _: c_int, _: c_int) -> c_int {
        0
    }
    unsafe extern "C" fn tracks(_: Raw, _: *mut *mut *mut MediaTrack) -> c_uint {
        0
    }
    unsafe extern "C" fn release_tracks(_: *mut *mut MediaTrack, _: c_uint) {}
    unsafe extern "C" fn format(_: Raw, _: Option<VmemSetup>, _: Option<VmemCleanup>) {}
    unsafe extern "C" fn callbacks(
        _: Raw,
        _: Option<VmemLock>,
        _: Option<VmemUnlock>,
        _: Option<VmemDisplay>,
        _: Raw,
    ) {
    }

    fn lib() -> &'static Lib {
        Box::leak(Box::new(Lib {
            instance_new: new_instance,
            instance_release: release_instance,
            media_new_path: new_media,
            media_new_location: new_media,
            media_release: release_media,
            player_new: new_player,
            player_release: release_player,
            player_play: int,
            player_stop: stop,
            player_set_pause: void_arg,
            player_is_playing: is_playing,
            player_get_state: int,
            player_get_length: time,
            player_get_time: time,
            player_set_time: set_time,
            player_set_rate: set_rate,
            player_get_rate: rate,
            player_next_frame: next_frame,
            player_get_fps: fps,
            event_manager: manager,
            event_attach: attach,
            event_detach: detach,
            audio_set_volume: int_arg,
            audio_set_mute: void_arg,
            audio_track_count: int,
            audio_get_track: int,
            video_get_track: int,
            audio_set_track: int_arg,
            audio_track_description: description,
            get_spu: int,
            set_spu: int_arg,
            spu_description: description,
            spu_count: spu_count_fn,
            track_description_release: release_description,
            add_slave,
            media_add_option: option,
            media_parse_with_options: parse,
            media_get_parsed_status: int,
            media_get_duration: time,
            media_tracks_get: tracks,
            media_tracks_release: release_tracks,
            video_set_format_callbacks: format,
            video_set_callbacks: callbacks,
        }))
    }

    fn player(lib: &'static Lib, path: &Path) -> Result<Player, String> {
        let (_, frames) = MappedFrames::create().unwrap();
        Player::open_with_lib(path, 3840, 3840, 1.0, 1.0, false, frames, lib)
    }

    #[test]
    fn every_constructor_fault_releases_each_acquired_resource_once() {
        let lib = lib();
        for stage in 1..=13 {
            FAULTS.with_borrow_mut(|f| {
                *f = Faults {
                    stage,
                    ..Default::default()
                }
            });
            assert!(player(lib, Path::new("test.mp4")).is_err());
            FAULTS.with_borrow(|f| {
                let expected: &[&str] = match stage {
                    1 => &[],
                    2 => &["instance"],
                    3 => &["media", "instance"],
                    _ => &["stop returned", "player", "media", "instance"],
                };
                assert_eq!(f.released, expected, "fault stage {stage}");
                assert_eq!(
                    f.detached.len(),
                    stage.saturating_sub(5),
                    "only attached events detach"
                );
            });
        }
        FAULTS.with_borrow_mut(|f| *f = Faults::default());
        assert!(player(lib, Path::new("nul\0name")).is_err());
        FAULTS.with_borrow(|f| assert_eq!(f.released, ["instance"]));
        FAULTS.with_borrow_mut(|f| *f = Faults::default());
        drop(player(lib, Path::new("test.mp4")).unwrap());
        FAULTS.with_borrow(|f| {
            assert_eq!(f.detached.len(), 9);
            assert_eq!(f.released, ["stop returned", "player", "media", "instance"]);
        });
    }

    fn source(w: u32, h: u32) -> VisibleGeometry {
        VisibleGeometry {
            width: w,
            height: h,
            sar_num: 1,
            sar_den: 1,
            orientation: 0,
            frame_rate_num: 0,
            frame_rate_den: 0,
        }
    }

    #[test]
    fn visible_geometry_is_not_coded_height_or_aligned_storage() {
        for (w, h) in [(3840, 2160), (2160, 3840), (3839, 2159), (7, 3)] {
            let layout = output_layout(source(w, h), (3840, 3840), 1).unwrap();
            assert_eq!((layout.width, layout.height), (w, h));
            assert!(layout.lines >= h);
            assert_eq!(layout.lines % 32, 0);
            assert_eq!(layout.stride % 32, 0);
            layout.byte_len().unwrap();
        }
        let mut anamorphic = source(720, 576);
        anamorphic.sar_num = 16;
        anamorphic.sar_den = 15;
        assert_eq!(anamorphic.display_size(), Ok((768, 576)));
        anamorphic.orientation = 6;
        assert_eq!(anamorphic.display_size(), Ok((576, 768)));
        let mut rotated = source(3840, 2160);
        rotated.orientation = 5;
        let layout = output_layout(rotated, (3840, 3840), 1).unwrap();
        assert_eq!((layout.width, layout.height), (2160, 3840));
    }

    fn shared() -> Box<Shared> {
        let (_, frames) = MappedFrames::create().unwrap();
        Box::new(Shared::new(frames, (3840, 3840)))
    }
    fn output(shared: &Shared, w: u32, h: u32) -> Raw {
        let generation = shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let mut output = Output::new(shared, FrameLayout::new(w, h, generation).unwrap()).unwrap();
        let ptr = (&raw mut *output).cast();
        shared.outputs.lock().push(output);
        ptr
    }

    /// MPEG-2 program streams and ASF hand the engine no usable track geometry during playback;
    /// the decoder's own picture size is the fallback, and a nonsense size is a controlled error.
    #[test]
    fn the_decoders_picture_size_is_the_fallback_geometry() {
        let fallback = shared();
        // The registration opaque starts as the Shared (libVLC hands setup void**); setup
        // replaces it with the per-format Output.
        let mut opaque: Raw = (&raw const *fallback).cast_mut().cast();
        let mut chroma = [0 as c_char; 4];
        let (mut w, mut h) = (1280 as c_uint, 720 as c_uint);
        let (mut pitch, mut lines) = (0 as c_uint, 0 as c_uint);
        // SAFETY: one live output registered exactly as libVLC's setup does.
        let ok = unsafe {
            vmem_setup(
                &mut opaque,
                chroma.as_mut_ptr(),
                &mut w,
                &mut h,
                &mut pitch,
                &mut lines,
            )
        };
        assert_eq!(ok, 1);
        assert_eq!((w, h), (1280, 720));
        assert!(pitch >= 1280 * 4 && lines >= 720);
        assert_eq!(fallback.width.load(Ordering::Acquire), 1280);
        // SAFETY: the output stays owned by `fallback`; retiring it is enough here.
        unsafe { vmem_cleanup(opaque) };

        let broken = shared();
        let mut opaque: Raw = (&raw const *broken).cast_mut().cast();
        let (mut w, mut h) = (0 as c_uint, 0 as c_uint);
        let (mut pitch, mut lines) = (0 as c_uint, 0 as c_uint);
        // SAFETY: as above, with an unusable coded size.
        let ok = unsafe {
            vmem_setup(
                &mut opaque,
                chroma.as_mut_ptr(),
                &mut w,
                &mut h,
                &mut pitch,
                &mut lines,
            )
        };
        assert_eq!(ok, 0);
        assert!(broken.output_error.lock().is_some());
    }

    #[test]
    fn stopping_and_exhausted_transport_always_return_aligned_backing() {
        let shared = shared();
        let output = output(&shared, 7, 3);
        let a = shared.frames.try_write().unwrap();
        let b = shared.frames.try_write().unwrap();
        for stopping in [false, true] {
            shared.stopping.store(stopping, Ordering::Release);
            let mut plane = std::ptr::null_mut();
            // SAFETY: the model follows successful setup, lock, native write, unlock, display.
            unsafe {
                let picture = vmem_lock(output, &mut plane);
                assert!(!plane.is_null());
                assert_eq!(plane as usize % 32, 0);
                std::ptr::write_bytes(plane.cast::<u8>(), 0x22, 32 * 32);
                vmem_unlock(output, picture, &plane);
                vmem_display(output, picture);
            }
        }
        assert_eq!(shared.published.load(Ordering::Acquire), 0);
        assert_eq!(shared.display_callbacks.load(Ordering::Relaxed), 2);
        assert_eq!(shared.discarded_frames.load(Ordering::Relaxed), 2);
        shared.frames.cancel_write(a);
        shared.frames.cancel_write(b);
    }

    #[test]
    fn old_pictures_keep_their_layout_and_retire_on_seek_or_reconfiguration() {
        let mut shared = shared();
        let old = output(&shared, 7, 3);
        let mut old_plane = std::ptr::null_mut();
        // SAFETY: both output generations remain owned while their picture callbacks run.
        unsafe {
            let old_picture = vmem_lock(old, &mut old_plane);
            let new = output(&shared, 3, 7);
            assert_eq!((*old_picture.cast::<Picture>()).layout.width, 7);
            old_plane.cast::<u8>().write(0x11);
            vmem_display(old, old_picture);
            assert_eq!(shared.published.load(Ordering::Acquire), 0);
            let mut plane = std::ptr::null_mut();
            let picture = vmem_lock(new, &mut plane);
            std::ptr::write_bytes(plane.cast::<u8>(), 0x33, 32 * 32);
            vmem_display(new, picture);
            let frame = shared.frames.read_frame().unwrap();
            assert_eq!((frame.width, frame.height), (3, 7));
            assert!(frame.bgra.iter().all(|&byte| byte == 0x33));
            let picture = vmem_lock(new, &mut plane);
            shared.seek_epoch.fetch_add(1, Ordering::AcqRel);
            vmem_display(new, picture);
            assert_eq!(shared.published_frames.load(Ordering::Relaxed), 1);
            vmem_cleanup(old);
            vmem_cleanup(new);
        }
    }

    #[test]
    fn close_keeps_callback_memory_through_stop_return_and_player_release() {
        FAULTS.with_borrow_mut(|f| *f = Faults::default());
        let player = player(lib(), Path::new("test.mp4")).unwrap();
        let ptr = output(&player.shared, 7, 3);
        FAULTS.with_borrow_mut(|f| f.teardown_output = ptr as usize);
        drop(player);
        FAULTS.with_borrow(|f| {
            assert_eq!(f.released, ["stop returned", "player", "media", "instance"])
        });
    }

    #[test]
    fn long_windows_paths_use_short_alias_or_a_file_uri() {
        let (uri, spec) = engine_media(Path::new(r"C:\clips\a.mp4"));
        assert!(!uri);
        assert_eq!(spec, r"C:\clips\a.mp4");
        // A path that does not exist has no 8.3 alias (and a test can't create one this long):
        // the URI fallback is used, with URL escaping.
        let spaced = format!(r"C:\clips\{}\a b #1.mp4", "d".repeat(260));
        let (uri, spec) = engine_media(Path::new(&spaced));
        assert!(uri);
        assert!(spec.starts_with("file:///C:/clips/"));
        assert!(spec.ends_with("a%20b%20%231.mp4"));
    }

    /// A real over-MAX_PATH file gets a shorter alias when the volume keeps 8.3 names; volumes
    /// without them fall back to the URI form (checked by the test above).
    #[test]
    fn a_real_long_path_resolves_through_its_alias_walk() {
        let root = std::env::temp_dir().join(format!("arke-long-{}", std::process::id()));
        let deep = root
            .join("d".repeat(90))
            .join("e".repeat(90))
            .join(format!("{}.mp4", "f".repeat(80)));
        std::fs::create_dir_all(deep.parent().unwrap()).unwrap();
        std::fs::write(&deep, b"x").unwrap();
        let walk = short_path(&deep);
        let cleaned = std::fs::remove_dir_all(&root);
        cleaned.unwrap();
        if let Some(short) = walk {
            assert!(short.chars().count() < deep.to_string_lossy().chars().count());
            assert!(short.contains('~') || short.len() < 120);
        }
    }

    #[test]
    fn a_picture_track_with_no_output_callback_is_a_session_error() {
        FAULTS.with_borrow_mut(|f| {
            *f = Faults {
                playing: true,
                position_ms: 600_000,
                ..Default::default()
            }
        });
        let mut stalled = player(lib(), Path::new("test.mp4")).unwrap();
        stalled.ready = true;
        stalled.video_expected = true;
        let mut early = Vec::new();
        stalled.pump(&mut |event| early.push(event));
        assert!(
            !early.iter().any(|e| matches!(e, Event::Error { .. })),
            "the clock starts at the first silent pump: {early:?}"
        );
        // A resume right after the open seeks first: that resets the silent clock, so the wait
        // for the seek's first picture is never mistaken for a stall.
        stalled.command(Command::Seek {
            position_ms: 600_000,
        });
        stalled.pump(&mut |event| early.push(event));
        assert!(
            !early.iter().any(|e| matches!(e, Event::Error { .. })),
            "seek reset the clock: {early:?}"
        );
        std::thread::sleep(SILENT_LIMIT + Duration::from_millis(10));
        let mut events = Vec::new();
        stalled.pump(&mut |event| events.push(event));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Error { reason } if reason.contains("no picture"))),
            "{events:?}"
        );
        // An audio-only file (no picture track) never trips it, and a delivered callback clears it.
        let mut audio_only = player(lib(), Path::new("test.mp4")).unwrap();
        audio_only.ready = true;
        audio_only.video_expected = false;
        let mut seen = Vec::new();
        audio_only.pump(&mut |event| seen.push(event));
        assert!(!seen.iter().any(|e| matches!(e, Event::Error { .. })));
        let mut delivered = player(lib(), Path::new("test.mp4")).unwrap();
        delivered.ready = true;
        delivered.video_expected = true;
        delivered
            .shared
            .display_callbacks
            .store(1, Ordering::Relaxed);
        let mut quiet = Vec::new();
        delivered.pump(&mut |event| quiet.push(event));
        assert!(!quiet.iter().any(|e| matches!(e, Event::Error { .. })));
        FAULTS.with_borrow_mut(|f| *f = Faults::default());
    }

    /// The acceptance failure: an embedded stream appearing after a junk sidecar request made the
    /// count grow and "confirmed" a file that never produced a track. Embedded discovery now
    /// settles before sidecars are offered, and a user choice cancels an unconfirmed attach.
    #[test]
    fn subtitle_confirmation_attributes_growth_to_the_requested_file() {
        FAULTS.with_borrow_mut(|f| {
            *f = Faults {
                position_ms: 500,
                ..Default::default()
            }
        });
        let mut settled = player(lib(), Path::new("test.mp4")).unwrap();
        settled.sidecars = vec![PathBuf::from(r"C:\clips\clip.srt")];
        let mut events = Vec::new();
        settled.pump(&mut |event| events.push(event));
        assert!(settled.sidecars_settled, "offered after playback started");
        assert!(settled.pending_attach.is_some(), "waiting for the track");

        // Embedded discovery grows the count: that confirms the requested file only because the
        // baseline was taken after the embedded streams settled in a real session.
        FAULTS.with_borrow_mut(|f| f.spu = 1);
        settled.pump(&mut |event| events.push(event));
        assert_eq!(settled.subtitle_intent, Some(-2));
        assert!(settled.pending_attach.is_none());
        assert!(!events.iter().any(|e| matches!(e, Event::TrackError { .. })));

        // A user choice outranks an attach that has not confirmed yet: the late confirmation
        // cannot silently override "Off".
        let mut chosen = player(lib(), Path::new("test.mp4")).unwrap();
        chosen.sidecars = vec![PathBuf::from(r"C:\clips\clip.srt")];
        let mut quiet = Vec::new();
        chosen.pump(&mut |event| quiet.push(event));
        assert!(chosen.pending_attach.is_some());
        chosen.command(Command::SelectSubtitle { id: -1 });
        assert!(chosen.pending_attach.is_none());
        FAULTS.with_borrow_mut(|f| f.spu = 2);
        chosen.pump(&mut |event| quiet.push(event));
        assert_eq!(chosen.subtitle_intent, Some(-1), "off survives the growth");

        // A file that never yields a track is a visible notice, not silence.
        FAULTS.with_borrow_mut(|f| {
            *f = Faults {
                spu: 2,
                position_ms: 500,
                ..Default::default()
            }
        });
        let mut junk = player(lib(), Path::new("test.mp4")).unwrap();
        junk.command(Command::AttachSubtitle {
            path: PathBuf::from(r"C:\clips\junk.srt"),
        });
        assert!(junk.pending_attach.is_some());
        let started = Instant::now();
        let mut events = Vec::new();
        while started.elapsed() < Duration::from_secs(3) {
            junk.pump(&mut |event| events.push(event));
            if events.iter().any(|e| matches!(e, Event::TrackError { .. })) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::TrackError { reason, .. } if reason.contains("not a subtitle"))),
            "{events:?}"
        );
        FAULTS.with_borrow_mut(|f| *f = Faults::default());
    }

    #[test]
    fn a_bad_publication_becomes_a_session_error_not_a_frame() {
        FAULTS.with_borrow_mut(|f| *f = Faults::default());
        let mut player = player(lib(), Path::new("test.mp4")).unwrap();
        let output = output(&player.shared, 7, 3);
        let mut plane = std::ptr::null_mut();
        // SAFETY: fault injection changes only the owned picture's layout before publication.
        unsafe {
            let picture = vmem_lock(output, &mut plane);
            (*picture.cast::<Picture>()).layout.lines = 0;
            vmem_display(output, picture);
        }
        let mut events = Vec::new();
        player.pump(&mut |event| events.push(event));
        assert!(
            matches!(&events[..], [Event::Error { reason }] if reason.contains("publication failed"))
        );
        assert_eq!(player.shared.published_frames.load(Ordering::Relaxed), 0);
        assert_eq!(player.shared.display_callbacks.load(Ordering::Relaxed), 1);
    }
}
