//! `vlcprobe` — isolated rendering/cadence probe for a pinned libVLC 3.0.x runtime.
//!
//! It loads `libvlc.dll` from an explicit directory (never a system VLC), plays one file and
//! measures what the stable public API can actually observe:
//!
//! * `vmem` mode: stable vout memory callbacks. Records the negotiated vout geometry, the
//!   lock→unlock interval libVLC spends on its own vout thread (its copy into our buffer), the
//!   display-callback cadence (the clock the frame is handed to the consumer) and — with
//!   `--consume-copy` — the cost of a consumer-side full-frame copy (the floor for an IPC read).
//! * `hwnd` mode: stable native window embedding (`libvlc_media_player_set_hwnd`) with VLC input
//!   handling disabled, the shape Arke's controls would have to live above.
//!
//! It is diagnostic. Display-callback timing is the playback clock, not proof of what the
//! compositor finally showed; physical-UHD cadence has to be observed at the presenting window.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use windows::core::PCSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PeekMessageW, PM_REMOVE,
    RegisterClassW, SW_SHOW, ShowWindow, TranslateMessage, WM_DESTROY, WNDCLASSW, WS_CLIPCHILDREN,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

// ───────────────────────── libVLC 3.0 ABI (loaded at run time) ─────────────────────────

type VlcInstance = c_void;
type VlcMedia = c_void;
type VlcMediaPlayer = c_void;

type FnNew = unsafe extern "C" fn(c_int, *const *const c_char) -> *mut VlcInstance;
type FnRelease = unsafe extern "C" fn(*mut VlcInstance);
type FnVersion = unsafe extern "C" fn() -> *const c_char;
type FnMediaNewPath = unsafe extern "C" fn(*mut VlcInstance, *const c_char) -> *mut VlcMedia;
type FnMediaRelease = unsafe extern "C" fn(*mut VlcMedia);
type FnMediaSlavesAdd =
    unsafe extern "C" fn(*mut VlcMedia, c_int, c_uint, *const c_char) -> c_int;
type FnPlayerNewFromMedia = unsafe extern "C" fn(*mut VlcMedia) -> *mut VlcMediaPlayer;
type FnPlayerRelease = unsafe extern "C" fn(*mut VlcMediaPlayer);
type FnPlayerPlay = unsafe extern "C" fn(*mut VlcMediaPlayer) -> c_int;
type FnPlayerStop = unsafe extern "C" fn(*mut VlcMediaPlayer);
type FnPlayerSetHwnd = unsafe extern "C" fn(*mut VlcMediaPlayer, *mut c_void);
type FnVideoSetCallbacks = unsafe extern "C" fn(
    *mut VlcMediaPlayer,
    Option<VmemLock>,
    Option<VmemUnlock>,
    Option<VmemDisplay>,
    *mut c_void,
);
type FnVideoSetFormatCallbacks =
    unsafe extern "C" fn(*mut VlcMediaPlayer, Option<VmemSetup>, Option<VmemCleanup>);
type FnPlayerSetKeyInput = unsafe extern "C" fn(*mut VlcMediaPlayer, c_uint);
type FnPlayerSetMouseInput = unsafe extern "C" fn(*mut VlcMediaPlayer, c_uint);
type FnPlayerGetLength = unsafe extern "C" fn(*mut VlcMediaPlayer) -> i64;
type FnPlayerGetTime = unsafe extern "C" fn(*mut VlcMediaPlayer) -> i64;
type FnPlayerSetTime = unsafe extern "C" fn(*mut VlcMediaPlayer, i64);
type FnAudioGetTrackCount = unsafe extern "C" fn(*mut VlcMediaPlayer) -> c_int;
type FnAudioGetTrack = unsafe extern "C" fn(*mut VlcMediaPlayer) -> c_int;
type FnAudioSetTrack = unsafe extern "C" fn(*mut VlcMediaPlayer, c_int) -> c_int;
type FnVideoGetSpuCount = unsafe extern "C" fn(*mut VlcMediaPlayer) -> c_int;
type FnGetSpu = unsafe extern "C" fn(*mut VlcMediaPlayer) -> c_int;
type FnSetSpu = unsafe extern "C" fn(*mut VlcMediaPlayer, c_int) -> c_int;
type FnMediaPlayerAddSlave =
    unsafe extern "C" fn(*mut VlcMediaPlayer, c_int, *const c_char, bool) -> c_int;
type FnMediaPlayerGetMedia = unsafe extern "C" fn(*mut VlcMediaPlayer) -> *mut VlcMedia;
type FnMediaGetStats = unsafe extern "C" fn(*mut VlcMedia, *mut MediaStats) -> c_int;
type FnMediaTracksGet = unsafe extern "C" fn(*mut VlcMedia, *mut *mut *mut MediaTrack) -> c_uint;
type FnMediaTracksRelease = unsafe extern "C" fn(*mut *mut MediaTrack, c_uint);

#[repr(C)]
struct MediaTrack {
    codec: u32, original_fourcc: u32, id: c_int, kind: c_int, profile: c_int, level: c_int,
    detail: *mut c_void, bitrate: c_uint, language: *mut c_char, description: *mut c_char,
}
#[repr(C)]
struct VideoTrack {
    height: c_uint, width: c_uint, sar_num: c_uint, sar_den: c_uint,
    frame_rate_num: c_uint, frame_rate_den: c_uint, orientation: c_int,
}

/// `libvlc_media_stats_t` as documented for 3.x (all fields `int` except the three bitrates).
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct MediaStats {
    read_bytes: c_int,
    input_bitrate: f32,
    demux_read_bytes: c_int,
    demux_bitrate: f32,
    demux_corrupted: c_int,
    demux_discontinuity: c_int,
    decoded_video: c_int,
    decoded_audio: c_int,
    displayed_pictures: c_int,
    lost_pictures: c_int,
    played_abuffers: c_int,
    lost_abuffers: c_int,
    sent_packets: c_int,
    sent_bytes: c_int,
    send_bitrate: f32,
}

type VmemLock = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> *mut c_void;
type VmemUnlock = unsafe extern "C" fn(*mut c_void, *mut c_void, *const *mut c_void);
type VmemDisplay = unsafe extern "C" fn(*mut c_void, *mut c_void);
type VmemSetup = unsafe extern "C" fn(
    *mut *mut c_void,
    *mut c_char,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
) -> c_uint;
type VmemCleanup = unsafe extern "C" fn(*mut c_void);

struct Vlc {
    lib: isize,
    version: FnVersion,
    new: FnNew,
    release: FnRelease,
    media_new_path: FnMediaNewPath,
    media_release: FnMediaRelease,
    media_slaves_add: FnMediaSlavesAdd,
    player_new_from_media: FnPlayerNewFromMedia,
    player_release: FnPlayerRelease,
    player_play: FnPlayerPlay,
    player_stop: FnPlayerStop,
    player_set_hwnd: FnPlayerSetHwnd,
    video_set_callbacks: FnVideoSetCallbacks,
    video_set_format_callbacks: FnVideoSetFormatCallbacks,
    player_set_key_input: FnPlayerSetKeyInput,
    player_set_mouse_input: FnPlayerSetMouseInput,
    player_get_length: FnPlayerGetLength,
    player_get_time: FnPlayerGetTime,
    player_set_time: FnPlayerSetTime,
    audio_get_track_count: FnAudioGetTrackCount,
    audio_get_track: FnAudioGetTrack,
    audio_set_track: FnAudioSetTrack,
    video_get_spu_count: FnVideoGetSpuCount,
    get_spu: FnGetSpu,
    set_spu: FnSetSpu,
    media_player_add_slave: FnMediaPlayerAddSlave,
    media_player_get_media: FnMediaPlayerGetMedia,
    media_get_stats: FnMediaGetStats,
    media_tracks_get: FnMediaTracksGet,
    media_tracks_release: FnMediaTracksRelease,
    video_get_track: FnAudioGetTrack,
}

fn hmodule(raw: isize) -> windows::Win32::Foundation::HMODULE {
    windows::Win32::Foundation::HMODULE(raw as *mut c_void)
}

impl Vlc {
    fn load(runtime: &std::path::Path) -> Result<Self, String> {
        let dll = runtime.join("libvlc.dll");
        let wide = windows::core::HSTRING::from(dll.as_os_str());
        // SAFETY: plain loader call with a NUL-terminated UTF-16 path owned by `wide`.
        let lib = unsafe { LoadLibraryExW(&wide, None, LOAD_WITH_ALTERED_SEARCH_PATH) }
            .map_err(|e| format!("LoadLibraryExW {}: {e}", dll.display()))?;
        let lib = lib.0 as isize;

        unsafe fn sym<T: Copy>(lib: isize, name: &str) -> Result<T, String> {
            let mut buf = Vec::with_capacity(name.len() + 1);
            buf.extend_from_slice(name.as_bytes());
            buf.push(0);
            // SAFETY: the module handle comes from LoadLibraryExW; the name is NUL-terminated.
            match unsafe { GetProcAddress(hmodule(lib), PCSTR(buf.as_ptr())) } {
                Some(f) => Ok(unsafe { std::mem::transmute_copy::<_, T>(&f) }),
                None => Err(format!(
                    "libvlc.dll is missing `{name}` — wrong runtime version?"
                )),
            }
        }

        // SAFETY: every name below is a documented libVLC 3.x C export with the signature above.
        unsafe {
            Ok(Self {
                lib,
                version: sym(lib, "libvlc_get_version")?,
                new: sym(lib, "libvlc_new")?,
                release: sym(lib, "libvlc_release")?,
                media_new_path: sym(lib, "libvlc_media_new_path")?,
                media_release: sym(lib, "libvlc_media_release")?,
                media_slaves_add: sym(lib, "libvlc_media_slaves_add")?,
                player_new_from_media: sym(lib, "libvlc_media_player_new_from_media")?,
                player_release: sym(lib, "libvlc_media_player_release")?,
                player_play: sym(lib, "libvlc_media_player_play")?,
                player_stop: sym(lib, "libvlc_media_player_stop")?,
                player_set_hwnd: sym(lib, "libvlc_media_player_set_hwnd")?,
                video_set_callbacks: sym(lib, "libvlc_video_set_callbacks")?,
                video_set_format_callbacks: sym(lib, "libvlc_video_set_format_callbacks")?,
                player_set_key_input: sym(lib, "libvlc_video_set_key_input")?,
                player_set_mouse_input: sym(lib, "libvlc_video_set_mouse_input")?,
                player_get_length: sym(lib, "libvlc_media_player_get_length")?,
                player_get_time: sym(lib, "libvlc_media_player_get_time")?,
                player_set_time: sym(lib, "libvlc_media_player_set_time")?,
                audio_get_track_count: sym(lib, "libvlc_audio_get_track_count")?,
                audio_get_track: sym(lib, "libvlc_audio_get_track")?,
                audio_set_track: sym(lib, "libvlc_audio_set_track")?,
                video_get_spu_count: sym(lib, "libvlc_video_get_spu_count")?,
                get_spu: sym(lib, "libvlc_video_get_spu")?,
                set_spu: sym(lib, "libvlc_video_set_spu")?,
                media_player_add_slave: sym(lib, "libvlc_media_player_add_slave")?,
                media_player_get_media: sym(lib, "libvlc_media_player_get_media")?,
                media_get_stats: sym(lib, "libvlc_media_get_stats")?,
                media_tracks_get: sym(lib, "libvlc_media_tracks_get")?,
                media_tracks_release: sym(lib, "libvlc_media_tracks_release")?,
                video_get_track: sym(lib, "libvlc_video_get_track")?,
            })
        }
    }
}

// ───────────────────────── 32-byte aligned pixel buffer ─────────────────────────

/// The stable memory-output contract wants plane addresses aligned to 32 bytes (64 is a multiple
/// and also satisfies a cache line).
struct Aligned {
    ptr: *mut u8,
    layout: std::alloc::Layout,
}

impl Aligned {
    fn new(len: usize) -> Self {
        let layout = std::alloc::Layout::from_size_align(len, 64).expect("valid layout");
        // SAFETY: allocating `len` bytes with the layout stored for the matching free.
        let ptr = unsafe { std::alloc::alloc(layout) };
        assert!(!ptr.is_null(), "out of memory for {len} bytes");
        Self { ptr, layout }
    }
    fn get(&self) -> *mut u8 {
        self.ptr
    }
}

impl Drop for Aligned {
    fn drop(&mut self) {
        // SAFETY: same layout as the allocation.
        unsafe { std::alloc::dealloc(self.ptr, self.layout) }
    }
}

// SAFETY: the buffer is plain memory, only touched from libVLC's vout thread and the probe thread.
unsafe impl Send for Aligned {}

// ───────────────────────── vmem consumer state ─────────────────────────

/// A mutex that ignores poisoning (a panicking callback must not wedge the probe).
struct Safe<T>(Mutex<T>);

impl<T> Safe<T> {
    fn new(v: T) -> Self {
        Self(Mutex::new(v))
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct ProbeOutput {
    probe: *const Probe,
    width: usize,
    height: usize,
    stride: usize,
    frame: Aligned,
    lock_at: Safe<Option<u64>>,
    retired: AtomicBool,
}

struct Probe {
    /// Set once the player exists, before playback can reach a vmem callback.
    source: Safe<Option<(*const Vlc, *mut VlcMedia, *mut VlcMediaPlayer)>>,
    outputs: Safe<Vec<Box<ProbeOutput>>>,
    width: AtomicU64,
    height: AtomicU64,
    stride: AtomicU64,
    displays: AtomicU64,
    /// µs since `t0` of each display callback.
    times: Safe<Vec<u64>>,
    /// lock→unlock durations in µs (libVLC's copy into our buffer).
    copy_us: Safe<Vec<u64>>,
    /// Consumer full-frame copy durations in µs, when `--consume-copy`.
    consume_us: Safe<Vec<u64>>,
    consume: Safe<Option<Box<Aligned>>>,
    /// When set: dump the first displayed frame after `dump_at_us` to this PPM path.
    dump: Safe<Option<(PathBuf, u64)>>,
    t0: Instant,
}

impl Probe {
    fn now_us(&self) -> u64 {
        self.t0.elapsed().as_micros() as u64
    }

    fn visible_size(&self) -> Option<(u32, u32)> {
        let (vlc, media, player) = (*self.source.lock())?;
        // SAFETY: callback sources remain alive through stop and player release.
        unsafe {
            let vlc = &*vlc;
            let selected = (vlc.video_get_track)(player);
            let mut tracks = std::ptr::null_mut();
            let count = (vlc.media_tracks_get)(media, &mut tracks);
            if tracks.is_null() { return None; }
            let mut videos = Vec::new();
            for i in 0..count as usize {
                let Some(track) = (*tracks.add(i)).as_ref() else { continue; };
                if track.kind != 1 || track.detail.is_null() { continue; }
                let video = &*track.detail.cast::<VideoTrack>();
                let (num, den) = if video.sar_num == 0 || video.sar_den == 0 { (1, 1) } else { (video.sar_num, video.sar_den) };
                let w = (u64::from(video.width) * u64::from(num) + u64::from(den) / 2) / u64::from(den);
                let size = u32::try_from(w).ok().map(|w| if video.orientation >= 4 { (video.height, w) } else { (w, video.height) });
                videos.push((track.id, size));
            }
            (vlc.media_tracks_release)(tracks, count);
            videos.iter().find(|(id, _)| *id == selected).and_then(|(_, size)| *size)
                .or_else(|| if selected == -1 && videos.len() == 1 { videos[0].1 } else { None })
        }
    }
}

unsafe extern "C" fn vmem_setup(
    opaque: *mut *mut c_void,
    chroma: *mut c_char,
    width: *mut c_uint,
    height: *mut c_uint,
    pitches: *mut c_uint,
    lines: *mut c_uint,
) -> c_uint {
    // SAFETY: libVLC passes back the `opaque` given to `libvlc_video_set_callbacks`; the
    // geometry pointers are non-null for the duration of this call.
    unsafe {
        let probe = &*(*opaque).cast::<Probe>();
        let coded = (*width, *height);
        let Some((w, h)) = probe.visible_size() else {
            eprintln!("vmem_setup refused: no selected-track visible geometry (coded {coded:?})");
            return 0;
        };
        if w == 0 || h == 0 || w > 8192 || h > 8192 { return 0; }
        let stride = (w as usize * 4).div_ceil(64) * 64;
        let storage_lines = (h as usize).div_ceil(32) * 32;
        let mut output = Box::new(ProbeOutput {
            probe, width: w as usize, height: h as usize, stride,
            frame: Aligned::new(stride * storage_lines), lock_at: Safe::new(None),
            retired: AtomicBool::new(false),
        });
        *opaque = (&raw mut *output).cast();
        let mut outputs = probe.outputs.lock();
        outputs.retain(|old| !old.retired.load(Ordering::Acquire));
        outputs.push(output);
        *width = w;
        *height = h;
        probe.width.store(w as u64, Ordering::Release);
        probe.height.store(h as u64, Ordering::Release);
        probe.stride.store(stride as u64, Ordering::Release);
        // "RV32": 32-bit RGB, byte order B,G,R,A on little-endian (VLC's RGB32).
        let tag = *b"RV32";
        std::ptr::copy_nonoverlapping(tag.as_ptr() as *const c_char, chroma, 4);
        *pitches = stride as c_uint;
        *lines = storage_lines as c_uint;
        eprintln!("vmem_setup: coded input={coded:?}, visible={w}x{h}, stride={stride}, storage lines={storage_lines}");
        1
    }
}

unsafe extern "C" fn vmem_cleanup(opaque: *mut c_void) {
    // SAFETY: this format is retired; storage remains owned through native teardown.
    unsafe { &*opaque.cast::<ProbeOutput>() }.retired.store(true, Ordering::Release);
}

unsafe extern "C" fn vmem_lock(opaque: *mut c_void, planes: *mut *mut c_void) -> *mut c_void {
    // SAFETY: as in `vmem_setup`.
    unsafe {
        let output = &*opaque.cast::<ProbeOutput>();
        let probe = &*output.probe;
        *output.lock_at.lock() = Some(probe.now_us());
        *planes = output.frame.get().cast();
        opaque
    }
}

unsafe extern "C" fn vmem_unlock(
    opaque: *mut c_void,
    _picture: *mut c_void,
    _planes: *const *mut c_void,
) {
    // SAFETY: as in `vmem_setup`.
    unsafe {
        let output = &*opaque.cast::<ProbeOutput>();
        let probe = &*output.probe;
        if let Some(at) = output.lock_at.lock().take() {
            let now = probe.now_us();
            probe.copy_us.lock().push(now.saturating_sub(at));
        }
    }
}

unsafe extern "C" fn vmem_display(_opaque: *mut c_void, picture: *mut c_void) {
    // SAFETY: picture is the output-specific id from lock; its layout cannot change.
    unsafe {
        let output = &*picture.cast::<ProbeOutput>();
        let probe = &*output.probe;
        let now = probe.now_us();
        probe.displays.fetch_add(1, Ordering::Relaxed);
        probe.times.lock().push(now);
        // One-shot frame dump for content/provenance evidence (PPM, BGR→RGB).
        let mut dump = probe.dump.lock();
        if let Some((path, at_us)) = dump.as_ref()
            && now >= *at_us
        {
            {
                let buf = &output.frame;
                let (w, h, stride) = (output.width, output.height, output.stride);
                let mut out = Vec::with_capacity(w * h * 3 + 32);
                out.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
                // SAFETY: the buffer covers `stride * h` bytes (sized in `vmem_setup`).
                let src = std::slice::from_raw_parts(buf.get(), stride * h);
                for row in src.chunks_exact(stride) {
                    for px in row[..w * 4].chunks_exact(4) {
                        out.extend_from_slice(&[px[2], px[1], px[0]]);
                    }
                }
                let _ = std::fs::write(path, &out);
                eprintln!("dumped {}x{} (stride {stride}) to {}", w, h, path.display());
            }
            *dump = None;
        } else {
            drop(dump);
        }
        let mut consume = probe.consume.lock();
        if let Some(dst) = consume.as_mut() {
            let len = output.stride * output.height;
            if dst.layout.size() < len { **dst = Aligned::new(len); }
            let start = probe.now_us();
            std::ptr::copy_nonoverlapping(output.frame.get(), dst.get(), len);
            let cost = probe.now_us().saturating_sub(start);
            probe.consume_us.lock().push(cost);
        }
    }
}

// ───────────────────────── a bare Win32 window for `hwnd` mode ─────────────────────────

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: standard window procedure dispatch.
    unsafe {
        match msg {
            WM_DESTROY => LRESULT(0),
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

fn make_window(w: i32, h: i32) -> Result<HWND, String> {
    let class = windows::core::HSTRING::from("VlcProbeWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: HINSTANCE(std::ptr::null_mut()),
        lpszClassName: windows::core::PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: registers one class and creates one window on this thread.
    unsafe {
        if RegisterClassW(&wc) == 0 {
            return Err(format!(
                "RegisterClassW: {}",
                windows::core::Error::from_thread()
            ));
        }
        CreateWindowExW(
            Default::default(),
            &class,
            &windows::core::HSTRING::from("vlcprobe"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VISIBLE,
            40,
            40,
            w,
            h,
            None,
            None,
            None,
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))
    }
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: plain message pump for this thread's window.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

// ───────────────────────── CPU accounting ─────────────────────────

fn cpu_ms() -> f64 {
    let mut creation = Default::default();
    let mut exit = Default::default();
    let mut kernel = Default::default();
    let mut user = Default::default();
    // SAFETY: out-pointers to local FILETIME structs.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok.is_err() {
        return f64::NAN;
    }
    let to_ms = |t: windows::Win32::Foundation::FILETIME| {
        ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 10_000.0
    };
    to_ms(kernel) + to_ms(user)
}

// ───────────────────────── statistics ─────────────────────────

const BACKSLASH: char = '\\';

fn pct(sorted: &[u64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx] as f64 / 1000.0
}

fn file_uri(path: &std::path::Path) -> String {
    // libVLC 3.x parses the URI as UTF-8: keep non-ASCII raw, escape only what breaks a URL.
    let s = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(s.len() + 8);
    out.push_str("file:///");
    for ch in s.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            ' ' => out.push_str("%20"),
            c if (c as u32) < 0x20 => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn main() {
    if let Err(error) = run() {
        eprintln!("probe failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut runtime = PathBuf::new();
    let mut media = PathBuf::new();
    let mut mode = String::from("vmem");
    let mut seconds = 15f64;
    let mut report = PathBuf::new();
    let mut win_w = 1280i32;
    let mut win_h = 720i32;
    let mut consume_copy = false;
    let mut subtitle: Option<PathBuf> = None;
    let mut late_subtitle: Option<PathBuf> = None;
    let mut audio_track: Option<i32> = None;
    let mut spu_track: Option<i32> = None;
    let mut start_ms: i64 = 0;
    let mut seek_test = false;
    let mut warmup = 3.0f64;
    let mut dump_frame: Option<PathBuf> = None;
    let mut dump_at = 3.0f64;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].clone();
        let mut next = || {
            i += 1;
            args.get(i).cloned().unwrap_or_default()
        };
        match a.as_str() {
            "--runtime" => runtime = PathBuf::from(next()),
            "--media" => media = PathBuf::from(next()),
            "--mode" => mode = next(),
            "--seconds" => seconds = next().parse().unwrap_or(15.0),
            "--report" => report = PathBuf::from(next()),
            "--width" => win_w = next().parse().unwrap_or(1280),
            "--height" => win_h = next().parse().unwrap_or(720),
            "--consume-copy" => consume_copy = true,
            "--subtitle" => subtitle = Some(PathBuf::from(next())),
            "--late-subtitle" => late_subtitle = Some(PathBuf::from(next())),
            "--audio-track" => audio_track = next().parse().ok(),
            "--spu" => spu_track = next().parse().ok(),
            "--start-ms" => start_ms = next().parse().unwrap_or(0),
            "--seek-test" => seek_test = true,
            "--warmup" => warmup = next().parse().unwrap_or(3.0),
            "--dump-frame" => dump_frame = Some(PathBuf::from(next())),
            "--dump-at" => dump_at = next().parse().unwrap_or(3.0),
            other => {
                eprintln!("unknown argument {other}");
                return Err("invalid probe arguments".into());
            }
        }
        i += 1;
    }
    if runtime.as_os_str().is_empty() || media.as_os_str().is_empty() {
        eprintln!(
            "usage: vlcprobe --runtime <dir> --media <file> [--mode vmem|hwnd] [--seconds N] \
             [--report out.json] [--consume-copy] [--subtitle f] [--late-subtitle f] \
             [--audio-track n] [--spu n] [--start-ms n] [--width px --height px]"
        );
        return Err("invalid probe arguments".into());
    }
    // SAFETY: process-wide DPI policy, set before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let vlc = match Vlc::load(&runtime) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("runtime: {e}");
            return Err(e);
        }
    };
    // SAFETY: returns a static string owned by the loaded library.
    let version = unsafe { CStr::from_ptr((vlc.version)()) }
        .to_string_lossy()
        .into_owned();

    // Isolation: no user config, no plugin-cache writes, no automatic subtitle discovery, no
    // title overlay; the caller drives subtitles explicitly (as Arke will).
    let options: Vec<String> = vec![
        "--ignore-config".into(),
        "--no-plugins-cache".into(),
        "--no-video-title-show".into(),
        "--no-sub-autodetect-file".into(),
        "--intf=dummy".into(),
    ];
    let options: Vec<CString> = options
        .iter()
        .map(|s| CString::new(s.as_str()).unwrap())
        .collect();
    let mut argv: Vec<*const c_char> = options.iter().map(|c| c.as_ptr()).collect();
    argv.push(std::ptr::null());

    // The 3.0 runtime has no `--plugin-path` option: the plugin tree is selected through the
    // environment, and `--ignore-config` keeps a user's VLC settings out of the instance.
    // SAFETY: single-threaded start-up, before any libVLC thread exists.
    unsafe {
        std::env::set_var("VLC_PLUGIN_PATH", runtime.join("plugins"));
    }

    // SAFETY: libVLC's documented construction path; all strings outlive the instance.
    let instance = unsafe { (vlc.new)(options.len() as c_int, argv.as_ptr()) };
    if instance.is_null() {
        eprintln!("libvlc_new failed");
        return Err("libvlc_new failed".into());
    }
    // Leaked on purpose: vmem callbacks keep this pointer past every local scope, and the
    // process is short-lived.
    let probe: &'static Probe = Box::leak(Box::new(Probe {
        source: Safe::new(None),
        outputs: Safe::new(Vec::new()),
        width: AtomicU64::new(0),
        height: AtomicU64::new(0),
        stride: AtomicU64::new(0),
        displays: AtomicU64::new(0),
        times: Safe::new(Vec::with_capacity(60 * 200)),
        copy_us: Safe::new(Vec::with_capacity(60 * 200)),
        consume_us: Safe::new(Vec::with_capacity(60 * 200)),
        consume: Safe::new(if consume_copy {
            Some(Box::new(Aligned::new(40 * 1024 * 1024)))
        } else {
            None
        }),
        dump: Safe::new(dump_frame.map(|p| (p, (dump_at * 1e6) as u64))),
        t0: Instant::now(),
    }));

    let media_c = CString::new(media.to_string_lossy().as_bytes()).unwrap();
    // SAFETY: `media_c` is a NUL-terminated UTF-8 path this call copies.
    let m = unsafe { (vlc.media_new_path)(instance, media_c.as_ptr()) };
    if m.is_null() {
        eprintln!("libvlc_media_new_path failed");
        std::process::exit(5);
    }
    if let Some(sub) = &subtitle {
        if let Ok(c) = CString::new(file_uri(sub)) {
            // SAFETY: media is live and not yet parsed; subtitle slave type is 0 in 3.x.
            let rc = unsafe { (vlc.media_slaves_add)(m, 0, 4, c.as_ptr()) };
            eprintln!("media_slaves_add({}) -> {rc}", sub.display());
        }
    }
    // SAFETY: media is live.
    let player = unsafe { (vlc.player_new_from_media)(m) };
    if player.is_null() {
        eprintln!("libvlc_media_player_new_from_media failed");
        std::process::exit(6);
    }
    // The media stays alive for `libvlc_media_get_stats` at the end.
    // SAFETY: the probe outlives the player (leaked), and vlc/media/player stay live until the
    // explicit teardown at the end of this function.
    unsafe {
        *probe.source.lock() = Some((&raw const vlc, m, player));
    }

    let mut hwnd: Option<HWND> = None;
    if mode == "vmem" {
        // SAFETY: the callbacks and `probe` outlive the player (the probe is leaked; the process
        // is short-lived). Setup replaces the opaque with its per-format Output.
        unsafe {
            (vlc.video_set_format_callbacks)(player, Some(vmem_setup), Some(vmem_cleanup));
            (vlc.video_set_callbacks)(
                player,
                Some(vmem_lock),
                Some(vmem_unlock),
                Some(vmem_display),
                std::ptr::from_ref(probe).cast_mut().cast(),
            );
        }
    } else {
        match make_window(win_w, win_h) {
            Ok(h) => {
                // SAFETY: the window lives until after playback stops.
                unsafe {
                    let _ = ShowWindow(h, SW_SHOW);
                    (vlc.player_set_hwnd)(player, h.0);
                    // Arke owns input: VLC must not steal keys or mouse.
                    (vlc.player_set_key_input)(player, 0);
                    (vlc.player_set_mouse_input)(player, 0);
                }
                hwnd = Some(h);
            }
            Err(e) => {
                eprintln!("window: {e}");
                std::process::exit(8);
            }
        }
    }

    let cpu_before = cpu_ms();
    // SAFETY: live, configured player.
    let rc = unsafe { (vlc.player_play)(player) };
    if rc != 0 {
        eprintln!("libvlc_media_player_play failed: {rc}");
        std::process::exit(9);
    }

    let started = Instant::now();
    // Seek latency: one predetermined target after another, each timed from `set_time` to the
    // first picture the engine presents afterwards (its display callback, scheduled on the
    // playback clock). 20 targets spread over the file, forward and back, none near the end.
    let mut seeks: Vec<(i64, u64)> = Vec::new();
    let mut seek_targets: Vec<i64> = Vec::new();
    if seek_test {
        seek_targets = vec![
            60_000, 20_000, 90_000, 30_000, 75_000, 15_000, 100_000, 45_000, 66_000, 24_000,
            84_000, 36_000, 54_000, 12_000, 96_000, 48_000, 72_000, 18_000, 60_000, 42_000,
        ];
        // Only what fits the file (the fixtures are ~135 s).
        seek_targets.retain(|ms| *ms + 10_000 < 130_000);
    }
    let mut seek_index = 0usize;
    let mut seek_started: Option<u64> = None;
    let mut displayed_before = 0u64;
    let mut last_report = started;
    let mut length_ms = 0i64;
    let mut audio_tracks = -1i32;
    let mut spu_count = -1i32;
    let mut selected_audio = i32::MIN;
    let mut selected_spu = i32::MIN;
    let mut late_done = false;
    let mut seek_done = start_ms == 0;
    let mut applied_audio = false;
    let mut applied_spu = false;

    while started.elapsed().as_secs_f64() < seconds {
        pump();
        // SAFETY: live player.
        unsafe {
            if length_ms == 0 {
                length_ms = (vlc.player_get_length)(player);
            }
            audio_tracks = (vlc.audio_get_track_count)(player);
            spu_count = (vlc.video_get_spu_count)(player);
            selected_audio = (vlc.audio_get_track)(player);
            selected_spu = (vlc.get_spu)(player);
        }
        if !seek_done && length_ms > 0 {
            // A start offset exercises the seek path before measuring.
            // SAFETY: live player.
            unsafe { (vlc.player_set_time)(player, start_ms) };
            eprintln!("seek({start_ms}) at t={:.2}s", started.elapsed().as_secs_f64());
            seek_done = true;
        }
        if !late_done
            && let Some(sub) = &late_subtitle
            && spu_count >= 0
            && started.elapsed().as_millis() > 1500
        {
            // Attaching during playback, the path a manual "load subtitle" uses.
            let rc = unsafe {
                match CString::new(file_uri(sub)) {
                    Ok(c) => (vlc.media_player_add_slave)(player, 0, c.as_ptr(), true),
                    Err(_) => -1,
                }
            };
            eprintln!("add_slave({}) -> {rc}", sub.display());
            late_done = true;
        }
        if !applied_audio
            && let Some(track) = audio_track
            && audio_tracks > 0
        {
            // SAFETY: live player.
            let rc = unsafe { (vlc.audio_set_track)(player, track) };
            eprintln!("audio_set_track({track}) -> {rc} (was {selected_audio})");
            applied_audio = true;
        }
        if !applied_spu
            && let Some(spu) = spu_track
            && spu_count > 0
        {
            // SAFETY: live player.
            let rc = unsafe { (vlc.set_spu)(player, spu) };
            eprintln!("set_spu({spu}) -> {rc} (was {selected_spu})");
            applied_spu = true;
        }
        if seek_test && seek_index < seek_targets.len() {
            let displayed = probe.displays.load(Ordering::Relaxed);
            if let Some(at) = seek_started {
                // The first picture after the seek: the display callback is the engine's own
                // "this frame is due now".
                if displayed > displayed_before {
                    seeks.push((seek_targets[seek_index], probe.now_us() - at));
                    seek_index += 1;
                    seek_started = None;
                }
            } else if length_ms > 0 || seek_index > 0 {
                let target = seek_targets[seek_index];
                displayed_before = displayed;
                // SAFETY: live player.
                unsafe { (vlc.player_set_time)(player, target) };
                seek_started = Some(probe.now_us());
            }
        }
        if last_report.elapsed().as_millis() > 500 {
            last_report = Instant::now();
            let d = probe.displays.load(Ordering::Relaxed);
            eprintln!(
                "t={:>5.1}s displays={d} size={}x{} time={}ms",
                started.elapsed().as_secs_f64(),
                probe.width.load(Ordering::Relaxed),
                probe.height.load(Ordering::Relaxed),
                unsafe { (vlc.player_get_time)(player) }
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    eprintln!("[shutdown] stopping player");
    // SAFETY: live player; `stop` joins the vout thread before `release`.
    unsafe {
        (vlc.player_stop)(player);
        eprintln!("[shutdown] stopped, releasing player");
        (vlc.player_release)(player);
        eprintln!("[shutdown] player released");
    }
    eprintln!("[shutdown] stopped; cpu");
    let cpu_after = cpu_ms();
    eprintln!("[shutdown] cpu done");
    if let Some(h) = hwnd {
        // SAFETY: window belongs to this thread and VLC no longer draws into it.
        unsafe {
            let _ = DestroyWindow(h);
        }
    }

    // ── statistics ──────────────────────────────────────────────────────────────
    let all_times = probe.times.lock().clone();
    let warmup_us = (warmup * 1e6) as u64;
    let times: Vec<u64> = all_times
        .iter()
        .copied()
        .filter(|&t| t >= warmup_us)
        .collect();
    let mut intervals: Vec<u64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    intervals.sort_unstable();
    let mut copy = probe.copy_us.lock().clone();
    copy.sort_unstable();
    let mut consume = probe.consume_us.lock().clone();
    consume.sort_unstable();
    let span_s = if times.len() > 1 {
        (times[times.len() - 1] - times[0]) as f64 / 1e6
    } else {
        0.0
    };
    let fps = if span_s > 0.0 {
        (times.len() - 1) as f64 / span_s
    } else {
        0.0
    };
    let gaps = intervals.iter().filter(|&&d| d > 100_000).count();
    let median = pct(&intervals, 0.5);

    // SAFETY: the media is still alive (held through the player) and the stats struct is C-layout.
    let mut stats = MediaStats::default();
    eprintln!("[shutdown] stats");
    // `m` is alive: the player released its reference but this one is still held.
    let stats_ok = unsafe { (vlc.media_get_stats)(m, &mut stats) == 1 };
    eprintln!("[shutdown] stats done");
    let peak_mb = peak_working_set_mb();
    eprintln!("[shutdown] peak done");

    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!(
        "  \"libvlc_version\": \"{}\",\n",
        version.replace('"', "")
    ));
    out.push_str(&format!("  \"runtime\": \"{}\",\n", runtime.display().to_string().replace(BACKSLASH, "/")));
    out.push_str(&format!("  \"media\": \"{}\",\n", media.display().to_string().replace(BACKSLASH, "/")));
    out.push_str(&format!("  \"mode\": \"{mode}\",\n"));
    out.push_str(&format!("  \"duration_ms\": {length_ms},\n"));
    out.push_str(&format!(
        "  \"vout_size\": \"{}x{}\",\n",
        probe.width.load(Ordering::Relaxed),
        probe.height.load(Ordering::Relaxed)
    ));
    out.push_str(&format!(
        "  \"vout_stride\": {},\n",
        probe.stride.load(Ordering::Relaxed)
    ));
    out.push_str(&format!("  \"displays_total\": {},\n", all_times.len()));
    out.push_str(&format!("  \"displays\": {},\n", times.len()));
    out.push_str(&format!("  \"warmup_s\": {warmup:.1},\n"));
    out.push_str(&format!("  \"measured_span_s\": {span_s:.3},\n"));
    out.push_str(&format!("  \"measured_fps\": {fps:.3},\n"));
    out.push_str(&format!("  \"interval_ms_median\": {median:.3},\n"));
    out.push_str(&format!("  \"interval_ms_p95\": {:.3},\n", pct(&intervals, 0.95)));
    out.push_str(&format!("  \"interval_ms_p99\": {:.3},\n", pct(&intervals, 0.99)));
    out.push_str(&format!(
        "  \"interval_ms_max\": {:.3},\n",
        pct(&intervals, 1.0)
    ));
    out.push_str(&format!("  \"gaps_over_100ms\": {gaps},\n"));
    out.push_str(&format!(
        "  \"libvlc_copy_ms_median\": {:.3},\n",
        pct(&copy, 0.5)
    ));
    out.push_str(&format!(
        "  \"libvlc_copy_ms_p95\": {:.3},\n",
        pct(&copy, 0.95)
    ));
    out.push_str(&format!(
        "  \"consume_copy_ms_median\": {:.3},\n",
        pct(&consume, 0.5)
    ));
    out.push_str(&format!(
        "  \"consume_copy_ms_p95\": {:.3},\n",
        pct(&consume, 0.95)
    ));
    out.push_str(&format!("  \"engine_stats_available\": {stats_ok},\n"));
    out.push_str(&format!("  \"engine_decoded_video\": {},\n", stats.decoded_video));
    out.push_str(&format!("  \"engine_displayed\": {},\n", stats.displayed_pictures));
    out.push_str(&format!("  \"engine_lost_pictures\": {},\n", stats.lost_pictures));
    out.push_str(&format!("  \"engine_decoded_audio\": {},\n", stats.decoded_audio));
    out.push_str(&format!("  \"engine_lost_abuffers\": {},\n", stats.lost_abuffers));
    out.push_str(&format!("  \"peak_working_set_mb\": {peak_mb:.1},\n"));
    if seek_test {
        let mut latencies: Vec<u64> = seeks.iter().map(|(_, us)| *us).collect();
        let done = latencies.len();
        latencies.sort_unstable();
        out.push_str(&format!("  \"seeks_done\": {done},\n"));
        out.push_str(&format!(
            "  \"seek_ms_median\": {:.0},\n",
            pct(&latencies, 0.5)
        ));
        out.push_str(&format!(
            "  \"seek_ms_p95\": {:.0},\n",
            pct(&latencies, 0.95)
        ));
        out.push_str(&format!(
            "  \"seek_ms_max\": {:.0},\n",
            pct(&latencies, 1.0)
        ));
        let over = latencies.iter().filter(|us| **us > 1_500_000).count();
        out.push_str(&format!("  \"seek_over_1500ms\": {over},\n"));
    }
    out.push_str(&format!("  \"audio_tracks\": {audio_tracks},\n"));
    out.push_str(&format!("  \"audio_selected\": {selected_audio},\n"));
    out.push_str(&format!("  \"spu_tracks\": {spu_count},\n"));
    out.push_str(&format!("  \"spu_selected\": {selected_spu},\n"));
    out.push_str(&format!(
        "  \"cpu_ms\": {:.0},\n",
        (cpu_after - cpu_before).max(0.0)
    ));
    out.push_str(&format!(
        "  \"cpu_pct_of_one_core\": {:.1},\n",
        ((cpu_after - cpu_before) / (seconds * 1000.0) * 100.0).max(0.0)
    ));
    out.push_str("  \"note\": \"display callbacks are the playback clock; they are not proof of what the compositor presented\"\n");
    out.push_str("}\n");
    print!("{out}");
    if !report.as_os_str().is_empty()
        && let Err(e) = std::fs::write(&report, &out)
    {
        eprintln!("report: {e}");
    }
    // SAFETY: no player uses the instance or the media any more.
    unsafe {
        eprintln!("[shutdown] releasing media");
        (vlc.media_release)(m);
        eprintln!("[shutdown] releasing instance");
        (vlc.release)(instance);
        eprintln!("[shutdown] done");
    }
    let _ = vlc.lib;
    Ok(())
}

/// Peak working set of this process in MiB, from the kernel's counters.
fn peak_working_set_mb() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Pmc {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            pmc: *mut Pmc,
            cb: u32,
        ) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
    }
    let mut pmc = Pmc::default();
    pmc.cb = std::mem::size_of::<Pmc>() as u32;
    // SAFETY: documented out-parameter call with a correctly sized struct.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) };
    if ok == 0 {
        f64::NAN
    } else {
        pmc.peak_working_set_size as f64 / (1024.0 * 1024.0)
    }
}
