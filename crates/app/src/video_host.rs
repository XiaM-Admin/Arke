//! Video playback runs in a separate process, `arke.exe --video-host`: decoders crash and hang on
//! damaged files, and the audio and CPU work stay out of Arke's process.
//!
//! - One host plays one file; closing Quick Look ends it (the job object ends it with Arke even if
//!   it is stuck in a decoder).
//! - Control and metadata are one JSON message per line over stdin/stdout; the picture travels
//!   through shared memory ([`MappedFrames`]: a header and two frame slots) so the UI always reads
//!   the latest frame, never a queue.
//! - Arke's reader thread copies the newest slot, builds a `RenderImage` there (off the UI thread)
//!   and forwards it as a [`VideoEvent`]; the UI only swaps the `Arc`.
//! - A host that doesn't answer within [`OPEN_TIMEOUT`] ([`OPEN_TIMEOUT_NETWORK`] on a share), or
//!   that exits before the file is open (a crash), counts as unable to play the file.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};

use crate::shell::{
    ShellError, VideoCommand, VideoEvent, VideoMeta, VideoOpenOptions, VideoPlayerHandle,
};

/// Starts arke.exe as a video host only: no window, no tray, no settings.
pub(crate) const HOST_ARG: &str = "--video-host";
/// Frames are fitted inside this, keeping their aspect ratio.
const MAX_W: u32 = 1920;
const MAX_H: u32 = 1080;
/// The longest side a frame may have.
const MAX_SIDE: u32 = MAX_W;
/// The pixels a frame may have: a 1920 × 1080 landscape frame and a 1080 × 1920 portrait one
/// both fit.
const MAX_AREA: u64 = MAX_W as u64 * MAX_H as u64;
/// Two slots: the host writes the one the reader isn't on.
const SLOT_COUNT: usize = 2;
const SLOT_BYTES: usize = (MAX_W as usize) * (MAX_H as usize) * 4;
/// The header has its own page so the frame slots start aligned.
const HEADER_BYTES: usize = 4096;
const AREA_BYTES: usize = HEADER_BYTES + SLOT_COUNT * SLOT_BYTES;
/// Longest opening a local file may take before it counts as unplayable.
#[cfg(not(test))]
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(test)]
const OPEN_TIMEOUT: Duration = Duration::from_millis(1500);
/// The same on a share, where the first read may have to wake a sleeping server.
#[cfg(not(test))]
const OPEN_TIMEOUT_NETWORK: Duration = Duration::from_secs(8);
#[cfg(test)]
const OPEN_TIMEOUT_NETWORK: Duration = Duration::from_millis(1500);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// What Arke asks of the running host.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Command {
    /// The first and only Open of a host: the file, the frame limit and the buffer to fill.
    Open {
        path: PathBuf,
        max_w: u32,
        max_h: u32,
        autoplay: bool,
        volume: f32,
        muted: bool,
        /// Speed to play at (1 is normal), applied as soon as the file is loaded (a load resets a
        /// speed set before it).
        rate: f64,
        frames: String,
    },
    Play,
    Pause,
    Seek {
        position_ms: u64,
    },
    SetVolume {
        volume: f32,
    },
    SetMuted {
        muted: bool,
    },
    SetRate {
        rate: f64,
    },
    Close,
}

/// What the host reports back.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Event {
    /// The file is open; the first frame follows.
    Ready {
        duration_ms: u64,
        width: u32,
        height: u32,
        has_audio: bool,
    },
    /// Playing, paused or ended, and where it is.
    State {
        playing: bool,
        ended: bool,
        position_ms: u64,
    },
    /// A frame is in the shared buffer, published as sequence `seq`.
    Frame { seq: u64, position_ms: u64 },
    /// The speed the engine plays at now (1 is normal), its own correction included.
    Rate { rate: f64 },
    /// Playback stopped for good; `reason` says why.
    Error { reason: String },
}

/// The URL Media Foundation opens for a Windows path: `C:\a b\c.mp4` becomes
/// `file:///C:/a%20b/c.mp4` and `\\nas\share\c.mp4` becomes `file://nas/share/c.mp4`.
///
/// Only the characters that would break the URL are percent-encoded, and only ASCII ones
/// (`%`, `#`, `?`, space, controls). Everything else, non-ASCII included, stays as it is:
/// Media Foundation decodes percent-escapes in the system ANSI code page, so UTF-8 escapes
/// turn a CJK path into mojibake and the file "cannot be played".
pub(crate) fn file_url(path: &Path) -> String {
    let text = path.as_os_str().to_string_lossy().replace('\\', "/");
    let mut url = String::from("file://");
    if let Some(share) = text.strip_prefix("//") {
        url.push_str(share);
    } else {
        url.push('/');
        url.push_str(text.trim_start_matches('/'));
    }
    let mut escaped = String::with_capacity(url.len());
    for c in url.chars() {
        let escape =
            c.is_ascii() && (c == '%' || c == '#' || c == '?' || c == ' ' || c.is_ascii_control());
        if !escape {
            escaped.push(c);
            continue;
        }
        let mut buf = [0u8; 4];
        for b in c.encode_utf8(&mut buf).as_bytes() {
            let _ = write!(escaped, "%{b:02X}");
        }
    }
    escaped
}

/// The frame size for a `width` x `height` video fitted inside `max_w` x `max_h`: its own size when
/// it is smaller, even sides otherwise (what the video scaler wants). The result always fits a
/// slot ([`fits`]).
pub(crate) fn fit_size(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let (width, height) = (width.max(2), height.max(2));
    let (max_w, max_h) = (max_w.clamp(2, MAX_SIDE), max_h.clamp(2, MAX_SIDE));
    // A video that already fits keeps its own size, odd sides and all.
    if width <= max_w && height <= max_h && fits(width, height) {
        return (width, height);
    }
    let mut scale = (f64::from(max_w) / f64::from(width)).min(f64::from(max_h) / f64::from(height));
    // A box taller than the slot is wide (a portrait card) may still ask for too many pixels.
    if !fits(width, height) {
        let area = f64::from(width) * f64::from(height);
        scale = scale.min((MAX_AREA as f64 / area).sqrt());
    }
    let fit =
        |side: u32, max: u32| (((f64::from(side) * scale).round() as u32).max(2) & !1).min(max);
    let (mut w, mut h) = (fit(width, max_w), fit(height, max_h));
    // Rounding can leave a pixel or two over the area; even steps down close that.
    while !fits(w, h) {
        w = (w - 2).max(2);
        h = (h - 2).max(2);
    }
    (w, h)
}

/// Whether a frame of this size fits a slot: an area limit, so either orientation is fine.
const fn fits(width: u32, height: u32) -> bool {
    width >= 2
        && height >= 2
        && width <= MAX_SIDE
        && height <= MAX_SIDE
        && (width as u64) * (height as u64) <= MAX_AREA
}

// ───────────────────────── Shared frames ─────────────────────────

/// The header of the shared buffer, read and written by both processes.
#[repr(C)]
struct Header {
    /// Bumped after each frame is published; 0 until the first one.
    write_seq: AtomicU64,
    /// The slot holding the newest frame.
    active_slot: AtomicU32,
    width: AtomicU32,
    height: AtomicU32,
    stride: AtomicU32,
    pts_ms: AtomicU64,
}

/// One frame copied out of the shared buffer.
pub(crate) struct Frame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
}

/// A named section holding the frame slots, mapped in both processes.
pub(crate) struct MappedFrames {
    map: HANDLE,
    base: MEMORY_MAPPED_VIEW_ADDRESS,
    view: *mut u8,
}

// SAFETY: the view is plain memory in a section both processes map; Arke reads it on its reader
// thread and the host writes it on its own.
unsafe impl Send for MappedFrames {}

impl Drop for MappedFrames {
    fn drop(&mut self) {
        // SAFETY: both come from `create`/`attach` below and are released once, here.
        unsafe {
            let _ = UnmapViewOfFile(self.base);
            let _ = CloseHandle(self.map);
        }
    }
}

impl MappedFrames {
    /// Creates the buffer Arke reads and names it for the host.
    pub(crate) fn create() -> std::io::Result<(String, Self)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            r"Local\ArkeVideo-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let wide = windows::core::HSTRING::from(name.as_str());
        // SAFETY: plain Win32 calls; the section is mapped read-write for its whole size, which is
        // what every accessor below relies on, and both handles are released in `Drop`.
        unsafe {
            let map = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                AREA_BYTES as u32,
                &wide,
            )?;
            let base = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, AREA_BYTES);
            if base.Value.is_null() {
                let _ = CloseHandle(map);
                return Err(std::io::Error::last_os_error());
            }
            Ok((
                name,
                Self {
                    map,
                    base,
                    view: base.Value.cast::<u8>(),
                },
            ))
        }
    }

    /// Maps the buffer Arke created, by the name it sent in the Open command.
    pub(crate) fn attach(name: &str) -> std::io::Result<Self> {
        let wide = windows::core::HSTRING::from(name);
        // SAFETY: as in `create`; a name without a section fails at `OpenFileMappingW`.
        unsafe {
            let map = OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, &wide)?;
            let base = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, AREA_BYTES);
            if base.Value.is_null() {
                let _ = CloseHandle(map);
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self {
                map,
                base,
                view: base.Value.cast::<u8>(),
            })
        }
    }

    #[allow(
        clippy::cast_ptr_alignment,
        reason = "a mapped view starts at a page boundary, which satisfies Header's alignment"
    )]
    fn header(&self) -> &Header {
        // SAFETY: the view starts with the header and lives as long as `self`.
        unsafe { &*self.view.cast::<Header>() }
    }

    const fn slot(&self, slot: usize, len: usize) -> &[u8] {
        // SAFETY: callers check the slot index and that `len` fits the slot.
        unsafe { std::slice::from_raw_parts(self.view.add(HEADER_BYTES + slot * SLOT_BYTES), len) }
    }

    /// Writes one frame (rows `src_stride` bytes apart in `src`) into the slot the reader isn't on,
    /// then publishes it. Returns its sequence number.
    pub(crate) fn write_frame(
        &mut self,
        width: u32,
        height: u32,
        src_stride: usize,
        src: &[u8],
        pts_ms: u64,
    ) -> u64 {
        if !fits(width, height) {
            return self.header().write_seq.load(Ordering::Relaxed);
        }
        let stride = width as usize * 4;
        if src.len() < src_stride * (height as usize - 1) + stride {
            return self.header().write_seq.load(Ordering::Relaxed);
        }
        let slot = 1 - (self.header().active_slot.load(Ordering::Acquire) as usize);
        let view = self.view;
        // SAFETY: the slot index is 0 or 1 and the slot holds `SLOT_BYTES`, at least
        // `stride * height` with the size checks above.
        let dst = unsafe {
            std::slice::from_raw_parts_mut(
                view.add(HEADER_BYTES + slot * SLOT_BYTES),
                stride * height as usize,
            )
        };
        for (dst_row, src_row) in dst
            .chunks_exact_mut(stride)
            .zip(src.chunks_exact(src_stride))
        {
            dst_row.copy_from_slice(&src_row[..stride]);
        }
        let header = self.header();
        header.width.store(width, Ordering::Relaxed);
        header.height.store(height, Ordering::Relaxed);
        header.stride.store(stride as u32, Ordering::Relaxed);
        header.pts_ms.store(pts_ms, Ordering::Relaxed);
        header.active_slot.store(slot as u32, Ordering::Release);
        header.write_seq.fetch_add(1, Ordering::Release) + 1
    }

    /// Copies the newest published frame, retrying once when the host replaced it mid-copy.
    pub(crate) fn read_frame(&mut self) -> Option<Frame> {
        for _ in 0..2 {
            let header = self.header();
            let seq = header.write_seq.load(Ordering::Acquire);
            if seq == 0 {
                return None;
            }
            let slot = header.active_slot.load(Ordering::Acquire) as usize;
            let (width, height) = (
                header.width.load(Ordering::Relaxed),
                header.height.load(Ordering::Relaxed),
            );
            if slot >= SLOT_COUNT || !fits(width, height) {
                return None;
            }
            let bgra = self
                .slot(slot, width as usize * height as usize * 4)
                .to_vec();
            if self.header().write_seq.load(Ordering::Acquire) == seq {
                return Some(Frame {
                    width,
                    height,
                    bgra,
                });
            }
        }
        None
    }
}

// ───────────────────────── Arke side ─────────────────────────

/// Starts a host for `path` and hands back the player with the channel its events come on.
pub(crate) fn open(
    path: &Path,
    options: &VideoOpenOptions,
) -> Result<(Box<dyn VideoPlayerHandle>, flume::Receiver<VideoEvent>), ShellError> {
    let (name, frames) = MappedFrames::create()
        .map_err(|e| ShellError::Host(format!("no shared memory for the video host: {e}")))?;
    let mut child =
        spawn().map_err(|e| ShellError::Host(format!("video host can't start: {e}")))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err(ShellError::Host("no pipes to the video host".into()));
    };
    let request = Command::Open {
        path: path.to_path_buf(),
        max_w: options.max_w.clamp(2, MAX_SIDE),
        max_h: options.max_h.clamp(2, MAX_SIDE),
        autoplay: options.autoplay,
        volume: options.volume,
        muted: options.muted,
        rate: options.rate,
        frames: name,
    };
    let line = serde_json::to_string(&request)
        .map_err(|e| ShellError::Host(format!("can't encode the video request: {e}")))?;
    if writeln!(stdin, "{line}")
        .and_then(|()| stdin.flush())
        .is_err()
    {
        let _ = child.kill();
        return Err(ShellError::Host("the video host ended at once".into()));
    }
    let (tx, events) = flume::unbounded();
    let ready = Arc::new(AtomicBool::new(false));
    let reader = start_reader(stdout, frames, tx.clone(), Arc::clone(&ready));
    if reader.is_err() {
        let _ = child.kill();
        return Err(ShellError::Host("no thread to read the video".into()));
    }
    if start_watchdog(path, ready, tx).is_err() {
        let _ = child.kill();
        return Err(ShellError::Host("no thread to watch the video".into()));
    }
    let player = Session {
        child,
        stdin: Mutex::new(Some(stdin)),
        closed: AtomicBool::new(false),
    };
    Ok((Box::new(player), events))
}

/// The host process and the pipe it reads commands from.
struct Session {
    child: Child,
    stdin: Mutex<Option<ChildStdin>>,
    closed: AtomicBool,
}

impl Session {
    fn send(&self, command: &Command) {
        let Ok(line) = serde_json::to_string(command) else {
            return;
        };
        let mut guard = self.stdin.lock();
        if let Some(stdin) = guard.as_mut()
            && writeln!(stdin, "{line}")
                .and_then(|()| stdin.flush())
                .is_err()
        {
            *guard = None;
        }
    }
}

impl VideoPlayerHandle for Session {
    fn control(&self, command: VideoCommand) {
        self.send(&match command {
            VideoCommand::Play => Command::Play,
            VideoCommand::Pause => Command::Pause,
            VideoCommand::Seek(position_ms) => Command::Seek { position_ms },
            VideoCommand::SetVolume(volume) => Command::SetVolume { volume },
            VideoCommand::SetMuted(muted) => Command::SetMuted { muted },
            VideoCommand::SetRate(rate) => Command::SetRate { rate },
        });
    }

    fn close(&mut self) {
        if self.closed.swap(true, Ordering::Relaxed) {
            return;
        }
        self.send(&Command::Close);
        *self.stdin.lock() = None;
        // The host ends on Close; killing it anyway means a stuck decoder can't keep playing audio.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

fn start_reader(
    stdout: ChildStdout,
    mut frames: MappedFrames,
    tx: flume::Sender<VideoEvent>,
    ready: Arc<AtomicBool>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("video-host-read".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(event) = serde_json::from_str::<Event>(&line) else {
                    continue;
                };
                let keep_going = match event {
                    Event::Ready {
                        duration_ms,
                        width,
                        height,
                        has_audio,
                    } => {
                        ready.store(true, Ordering::Relaxed);
                        tx.send(VideoEvent::Ready(VideoMeta {
                            duration_ms,
                            width,
                            height,
                            has_audio,
                        }))
                        .is_ok()
                    }
                    Event::State {
                        playing,
                        ended,
                        position_ms,
                    } => tx
                        .send(VideoEvent::State {
                            playing,
                            ended,
                            position_ms,
                        })
                        .is_ok(),
                    Event::Frame { position_ms, .. } => {
                        match frames.read_frame().and_then(|frame| {
                            crate::media::bgra_to_render_image(
                                frame.width,
                                frame.height,
                                frame.bgra,
                            )
                        }) {
                            Some(image) => {
                                tx.send(VideoEvent::Frame { image, position_ms }).is_ok()
                            }
                            None => true,
                        }
                    }
                    Event::Rate { rate } => tx.send(VideoEvent::Rate(rate)).is_ok(),
                    Event::Error { reason } => tx.send(VideoEvent::Error(reason)).is_ok(),
                };
                if !keep_going {
                    break;
                }
            }
            // The host ended: a crash, or it was closed. A closed session has dropped its
            // receiver, so only a real loss reaches the UI.
            let _ = tx.send(VideoEvent::Error("the video host stopped".into()));
        })
        .map(|_| ())
}

/// Gives up on a host that doesn't open the file in time: the UI shows the poster and says the
/// format can't be played here.
fn start_watchdog(
    path: &Path,
    ready: Arc<AtomicBool>,
    tx: flume::Sender<VideoEvent>,
) -> std::io::Result<()> {
    let timeout = if arke_core::path::is_unc(path) {
        OPEN_TIMEOUT_NETWORK
    } else {
        OPEN_TIMEOUT
    };
    let path = path.to_path_buf();
    std::thread::Builder::new()
        .name("video-open-watch".into())
        .spawn(move || {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if ready.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            if !ready.load(Ordering::Relaxed) {
                log::warn!(
                    "video host: {} did not open in {} ms",
                    path.display(),
                    timeout.as_millis()
                );
                let _ = tx.send(VideoEvent::Error("the video host did not answer".into()));
            }
        })
        .map(|_| ())
}

/// The command that starts a host: this exe with [`HOST_ARG`]; in tests the test binary running
/// only `tests::host_child`.
fn host_command() -> std::io::Result<ProcessCommand> {
    let exe = std::env::current_exe()?;
    let mut command = ProcessCommand::new(exe);
    if cfg!(test) {
        command
            .args([
                "video_host::tests::host_child",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env("ARKE_VIDEO_HOST_CHILD", "1");
    } else {
        command.arg(HOST_ARG);
    }
    Ok(command)
}

fn spawn() -> std::io::Result<Child> {
    let child = host_command()?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .spawn()?;
    crate::thumb_host::end_with_arke(&child, "video");
    Ok(child)
}

// ───────────────────────── Host side ─────────────────────────

/// Entry point of `arke.exe --video-host`: waits for the Open command, plays until Close, and ends
/// with the pipe.
pub(crate) fn run() {
    let (tx, rx) = flume::unbounded::<Command>();
    let _ = std::thread::Builder::new()
        .name("video-host-in".into())
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Ok(command) = serde_json::from_str(&line)
                    && tx.send(command).is_err()
                {
                    break;
                }
            }
        });
    let mut out = std::io::stdout().lock();
    let Ok(Command::Open {
        path,
        max_w,
        max_h,
        autoplay,
        volume,
        muted,
        rate,
        frames,
    }) = rx.recv()
    else {
        return;
    };
    let Ok(frames) = MappedFrames::attach(&frames) else {
        send(
            &mut out,
            &Event::Error {
                reason: "no shared memory to draw in".into(),
            },
        );
        return;
    };
    let mut player = match Player::open(&path, max_w, max_h, rate, volume, muted, frames) {
        Ok(player) => player,
        Err(reason) => {
            send(&mut out, &Event::Error { reason });
            return;
        }
    };
    if autoplay {
        player.command(Command::Play);
    }
    loop {
        match rx.recv_timeout(player.idle()) {
            Ok(Command::Close) | Err(flume::RecvTimeoutError::Disconnected) => break,
            // A second Open never comes; ignore it rather than starting over. A timeout just
            // means no command arrived: pump the player below.
            Ok(Command::Open { .. }) | Err(flume::RecvTimeoutError::Timeout) => {}
            Ok(command) => player.command(command),
        }
        player.pump(&mut |event| send(&mut out, &event));
    }
}

fn send(out: &mut impl Write, event: &Event) {
    let Ok(line) = serde_json::to_string(event) else {
        return;
    };
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

#[cfg(not(test))]
use crate::win_video::Player;
#[cfg(test)]
use fake::Player;

/// Stands in for Media Foundation in the tests, which have no codecs to lean on: the file name
/// chooses what happens and frames are plain colors at 30 fps for a minute.
#[cfg(test)]
mod fake {
    use super::{Command, Duration, Event, Instant, MappedFrames, Path};

    const FRAME: Duration = Duration::from_millis(33);
    const STATE: Duration = Duration::from_millis(250);

    #[allow(
        clippy::struct_excessive_bools,
        reason = "the stand-in player's state needs its four flags"
    )]
    pub(crate) struct Player {
        frames: MappedFrames,
        width: u32,
        height: u32,
        duration_ms: u64,
        position_ms: u64,
        playing: bool,
        ended: bool,
        ready: bool,
        /// A command changed the state; a State event is due.
        dirty: bool,
        seq: u64,
        last_frame: Instant,
        last_state: Option<Instant>,
    }

    impl Player {
        pub(crate) fn open(
            path: &Path,
            max_w: u32,
            max_h: u32,
            _rate: f64,
            _volume: f32,
            _muted: bool,
            frames: MappedFrames,
        ) -> Result<Self, String> {
            let name = path
                .file_name()
                .map_or_default(|n| n.to_string_lossy().into_owned());
            if name.starts_with("hang") {
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                }
            }
            if name.starts_with("crash") {
                std::process::exit(3);
            }
            if name.starts_with("error") {
                return Err("cannot play this file (test)".into());
            }
            if name.starts_with("slow") {
                std::thread::sleep(Duration::from_millis(300));
            }
            let (width, height) = (max_w.clamp(2, 64), max_h.clamp(2, 36));
            Ok(Self {
                frames,
                width,
                height,
                duration_ms: 60_000,
                position_ms: 0,
                playing: false,
                ended: false,
                ready: false,
                dirty: true,
                seq: 0,
                last_frame: Instant::now(),
                last_state: None,
            })
        }

        pub(crate) fn command(&mut self, command: Command) {
            match command {
                Command::Open { .. }
                | Command::Close
                | Command::SetVolume { .. }
                | Command::SetMuted { .. }
                | Command::SetRate { .. } => {}
                Command::Play => {
                    if self.ended {
                        self.position_ms = 0;
                        self.ended = false;
                    }
                    self.playing = true;
                    self.dirty = true;
                }
                Command::Pause => {
                    self.playing = false;
                    self.dirty = true;
                }
                Command::Seek { position_ms } => {
                    self.position_ms = position_ms.min(self.duration_ms);
                    self.ended = false;
                    self.write_frame();
                    self.dirty = true;
                }
            }
        }

        pub(crate) fn pump(&mut self, emit: &mut dyn FnMut(Event)) {
            if !self.ready {
                self.ready = true;
                emit(Event::Ready {
                    duration_ms: self.duration_ms,
                    width: self.width,
                    height: self.height,
                    has_audio: true,
                });
            }
            if self.playing && !self.ended && self.last_frame.elapsed() >= FRAME {
                self.last_frame = Instant::now();
                self.position_ms = (self.position_ms + 33).min(self.duration_ms);
                self.write_frame();
                emit(Event::Frame {
                    seq: self.seq,
                    position_ms: self.position_ms,
                });
                if self.position_ms >= self.duration_ms {
                    self.playing = false;
                    self.ended = true;
                    self.dirty = true;
                }
            }
            let due = self
                .last_state
                .is_none_or(|at: Instant| at.elapsed() >= STATE);
            if self.dirty && due {
                self.last_state = Some(Instant::now());
                self.dirty = false;
                emit(Event::State {
                    playing: self.playing,
                    ended: self.ended,
                    position_ms: self.position_ms,
                });
            }
        }

        pub(crate) fn idle(&self) -> Duration {
            if self.playing {
                Duration::from_millis(5)
            } else {
                Duration::from_millis(25)
            }
        }

        fn write_frame(&mut self) {
            let bytes = (self.position_ms % 251) as u8;
            let pixels = vec![bytes; (self.width as usize) * (self.height as usize) * 4];
            self.seq = self.frames.write_frame(
                self.width,
                self.height,
                self.width as usize * 4,
                &pixels,
                self.position_ms,
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The host process in tests: the test binary started by [`host_command`] runs only this.
    #[test]
    #[ignore = "started by the video host tests as their host process"]
    #[allow(
        clippy::print_stdout,
        reason = "ends the harness's line so replies start on their own"
    )]
    fn host_child() {
        if std::env::var_os("ARKE_VIDEO_HOST_CHILD").is_some() {
            // The harness has printed "test ... " without a line break: events start on a line of
            // their own.
            println!();
            run();
            std::process::exit(0);
        }
    }

    fn options() -> VideoOpenOptions {
        VideoOpenOptions {
            max_w: 320,
            max_h: 180,
            autoplay: true,
            volume: 1.0,
            muted: false,
            rate: 1.0,
        }
    }

    fn wait(rx: &flume::Receiver<VideoEvent>, what: &str) -> VideoEvent {
        rx.recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|e| panic!("no {what}: {e}"))
    }

    #[test]
    fn a_written_frame_reads_back_whole() {
        let (_, mut frames) = MappedFrames::create().expect("a buffer");
        assert!(frames.read_frame().is_none(), "no frame before the first");
        let pixels: Vec<u8> = (0..4 * 4 * 4).map(|i| i as u8).collect();
        let seq = frames.write_frame(4, 4, 16, &pixels, 40);
        assert_eq!(seq, 1);
        let frame = frames.read_frame().expect("the frame");
        assert_eq!((frame.width, frame.height), (4, 4));
        assert_eq!(frame.bgra, pixels);
    }

    /// The host writes while Arke reads: a frame is either wholly one or wholly the other, never a
    /// mix, and a torn copy is retried or skipped.
    #[test]
    fn a_frame_read_while_it_is_replaced_is_never_half_written() {
        let (name, mut writer) = MappedFrames::create().expect("a buffer");
        let mut reader = MappedFrames::attach(&name).expect("a second view");
        let (w, h) = (32u32, 18u32);
        let done = Arc::new(AtomicBool::new(false));
        let writing = Arc::clone(&done);
        let thread = std::thread::spawn(move || {
            let mut ink = 0u8;
            while !writing.load(Ordering::Relaxed) {
                let pixels = vec![ink; (w * h * 4) as usize];
                writer.write_frame(w, h, (w * 4) as usize, &pixels, 0);
                ink = ink.wrapping_add(51);
            }
        });
        let mut seen = 0;
        // Read until the writer has published a good number of frames, within a deadline: a fixed
        // count of reads can run out before the writer thread gets the CPU under a loaded test run,
        // and "no torn frame" is only meaningful once some frames were read.
        let deadline = Instant::now() + Duration::from_secs(10);
        while seen < 2_000 && Instant::now() < deadline {
            if let Some(frame) = reader.read_frame() {
                seen += 1;
                let first = &frame.bgra[..4];
                let (pixels, _) = frame.bgra.as_chunks::<4>();
                assert!(
                    pixels.iter().all(|p| p.as_slice() == first),
                    "a torn frame was handed out"
                );
            }
        }
        done.store(true, Ordering::Relaxed);
        thread.join().expect("the writer");
        assert!(seen > 0, "nothing was read");
    }

    #[test]
    fn commands_and_events_survive_the_pipe() {
        let line = serde_json::to_string(&Command::Seek { position_ms: 1500 }).expect("encoded");
        assert!(matches!(
            serde_json::from_str::<Command>(&line),
            Ok(Command::Seek { position_ms: 1500 })
        ));
        let line = serde_json::to_string(&Event::Frame {
            seq: 7,
            position_ms: 210,
        })
        .expect("encoded");
        assert!(matches!(
            serde_json::from_str::<Event>(&line),
            Ok(Event::Frame {
                seq: 7,
                position_ms: 210
            })
        ));
    }

    /// A speed asked for reaches the host as its own command, and the speed it settled on comes
    /// back as an event: the UI shows only what the engine reports.
    #[test]
    fn set_rate_round_trips() {
        let line = serde_json::to_string(&Command::SetRate { rate: 1.5 }).expect("encoded");
        assert!(matches!(
            serde_json::from_str::<Command>(&line),
            Ok(Command::SetRate { rate }) if (rate - 1.5).abs() < f64::EPSILON
        ));
        let line = serde_json::to_string(&Event::Rate { rate: 0.75 }).expect("encoded");
        assert!(matches!(
            serde_json::from_str::<Event>(&line),
            Ok(Event::Rate { rate }) if (rate - 0.75).abs() < f64::EPSILON
        ));
        // The open carries the speed too, so a new video starts at the one last chosen.
        let line = serde_json::to_string(&Command::Open {
            path: PathBuf::from(r"C:\clips\holiday.mp4"),
            max_w: 1920,
            max_h: 1080,
            autoplay: false,
            volume: 1.,
            muted: false,
            rate: 2.,
            frames: "arke-video".into(),
        })
        .expect("encoded");
        assert!(matches!(
            serde_json::from_str::<Command>(&line),
            Ok(Command::Open { rate, .. }) if (rate - 2.).abs() < f64::EPSILON
        ));
    }

    #[test]
    fn a_windows_path_becomes_a_file_url() {
        let url = |path: &str| file_url(Path::new(path));
        assert_eq!(url(r"C:\clips\holiday.mp4"), "file:///C:/clips/holiday.mp4");
        assert_eq!(
            url(r"C:\my clips\a#1 100%.mp4"),
            "file:///C:/my%20clips/a%231%20100%25.mp4"
        );
        assert_eq!(url(r"\\nas\share\a b.mp4"), "file://nas/share/a%20b.mp4");
        // Non-ASCII stays raw: MF decodes percent-escapes as ANSI, which would garble this.
        assert_eq!(url("C:\\视频\\一.mp4"), "file:///C:/视频/一.mp4");
    }

    #[test]
    fn frames_fit_the_stage_without_upscaling() {
        assert_eq!(fit_size(1920, 1080, 1920, 1080), (1920, 1080));
        assert_eq!(fit_size(3840, 2160, 1920, 1080), (1920, 1080));
        assert_eq!(fit_size(1280, 720, 1920, 1080), (1280, 720));
        assert_eq!(fit_size(1000, 2000, 1920, 1080), (540, 1080));
        assert_eq!(fit_size(16, 9, 600, 400), (16, 9));
    }

    /// A portrait video in a box the stage's long side on both axes (the orientation isn't known
    /// when the player starts): it keeps its height, and the slot's area, not its 1080 height,
    /// is what bounds it.
    #[test]
    fn a_portrait_frame_keeps_its_height() {
        assert_eq!(fit_size(1080, 1920, 1920, 1920), (1080, 1920));
        assert_eq!(fit_size(2160, 3840, 1920, 1920), (1080, 1920));
        assert_eq!(fit_size(3840, 2160, 1920, 1920), (1920, 1080));
        // A 1280 × 800 window: the stage's long side is about 1126 device pixels.
        let (w, h) = fit_size(1080, 1920, 1126, 1126);
        assert_eq!((w, h), (632, 1126));
        assert!(fits(w, h));
        assert_eq!(w % 2, 0, "the scaler wants even sides");
        assert!(
            (i64::from(w) * 16 - i64::from(h) * 9).abs() <= 32,
            "9:16 kept: {w} × {h}"
        );
    }

    /// Whatever comes in, the size handed back fits a slot: never more than 1920 × 1080 pixels
    /// and never a side over 1920, so a write can't run past the slot whatever the stage asks.
    #[test]
    fn fit_size_never_exceeds_the_slot() {
        let sides = [
            1, 2, 3, 7, 16, 100, 1079, 1080, 1081, 1920, 1921, 2000, 3840, 4000,
        ];
        let boxes = [1, 2, 100, 640, 1126, 1920, 4400];
        for &w in &sides {
            for &h in &sides {
                for &mw in &boxes {
                    for &mh in &boxes {
                        let (fw, fh) = fit_size(w, h, mw, mh);
                        assert!(
                            fits(fw, fh),
                            "fit_size({w}, {h}, {mw}, {mh}) = {fw} × {fh} doesn't fit a slot"
                        );
                        // Smaller than what was asked for, or the same: never scaled up.
                        assert!(
                            fw <= w.max(2) && fh <= h.max(2),
                            "upscaled {w} × {h} to {fw} × {fh}"
                        );
                    }
                }
            }
        }
    }

    /// A slot holds a portrait frame at full size, and one with too many pixels is refused without
    /// disturbing the frame already there.
    #[test]
    fn a_portrait_frame_fits_a_slot() {
        let (_, mut frames) = MappedFrames::create().expect("a buffer");
        let (w, h) = (1080u32, 1920u32);
        let seq = frames.write_frame(w, h, (w * 4) as usize, &vec![0; (w * h * 4) as usize], 0);
        assert_eq!(seq, 1, "the portrait frame was written");
        let frame = frames.read_frame().expect("the frame");
        assert_eq!((frame.width, frame.height), (1080, 1920));

        for (w, h) in [(1921u32, 1080u32), (1081, 1920), (1921, 1921)] {
            let seq =
                frames.write_frame(w, h, (w * 4) as usize, &vec![0; (w * h * 4) as usize], 10);
            assert_eq!(seq, 1, "{w} × {h} was refused");
        }
        let frame = frames.read_frame().expect("the frame is still there");
        assert_eq!((frame.width, frame.height), (1080, 1920));
    }

    /// A real host process opens a file, reports its metadata, sends frames, seeks and pauses.
    #[test]
    fn a_host_plays_a_file() {
        let path = PathBuf::from(r"C:\clips\holiday.mp4");
        let (mut player, events) = open(&path, &options()).expect("a host");
        match wait(&events, "metadata") {
            VideoEvent::Ready(meta) => {
                assert_eq!(meta.duration_ms, 60_000);
                assert!(meta.width > 0 && meta.height > 0);
                assert!(meta.has_audio);
            }
            _ => panic!("no metadata"),
        }
        loop {
            match wait(&events, "a frame") {
                VideoEvent::Frame { image, .. } => {
                    assert!(image.size(0).width.0 > 0);
                    break;
                }
                VideoEvent::State { .. } => {}
                _ => panic!("unexpected event"),
            }
        }
        player.control(VideoCommand::Seek(30_000));
        loop {
            if let VideoEvent::State { position_ms, .. } = wait(&events, "the seek")
                && position_ms >= 30_000
            {
                break;
            }
        }
        player.control(VideoCommand::Pause);
        player.close();
    }

    /// A host that exits before the file is open (a crash) is reported, not hung on.
    #[test]
    fn a_crashing_host_is_reported() {
        let path = PathBuf::from(r"C:\clips\crash.mp4");
        let (_, events) = open(&path, &options()).expect("a host");
        assert!(matches!(wait(&events, "an error"), VideoEvent::Error(_)));
    }

    /// A file its decoder refuses is reported at once.
    #[test]
    fn a_file_that_cannot_be_played_is_reported() {
        let path = PathBuf::from(r"C:\clips\error.mp4");
        let (_, events) = open(&path, &options()).expect("a host");
        assert!(matches!(wait(&events, "an error"), VideoEvent::Error(_)));
    }

    /// A host stuck before the file opens is given up on after the timeout.
    #[test]
    fn a_host_that_never_opens_is_given_up_on() {
        let path = PathBuf::from(r"C:\clips\hang.mp4");
        let started = Instant::now();
        // The player stays alive: dropping it would close (and kill) the host it started.
        let (_player, events) = open(&path, &options()).expect("a host");
        assert!(matches!(wait(&events, "an error"), VideoEvent::Error(_)));
        assert!(started.elapsed() >= OPEN_TIMEOUT, "waited for the timeout");
        assert!(
            started.elapsed() < OPEN_TIMEOUT * 4,
            "gave up soon after the timeout"
        );
    }
}
