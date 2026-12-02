//! Everything (voidtools) as the search backend for "this PC" (`Scope::Computer`).
//!
//! Everything indexes every NTFS volume itself and other programs query that index, so Arke can
//! answer whole-PC searches without building a second index. This module is that client:
//!
//! - [`Backend::probe`]: a running Everything client answers `EVERYTHING_WM_IPC` on its window
//!   (`EVERYTHING_TASKBAR_NOTIFICATION`, or `..._(1.5a)` for Everything 1.5 alpha's named
//!   instance), and the services `Everything` / `Everything (1.5a)` say whether a client can be
//!   started at all.
//! - [`Backend::launch`]: starts an installed client with `-startup` (hidden, into the tray, and
//!   never through UAC).
//! - [`Backend::query`]: one IPC2 query (`EVERYTHING_IPC_COPYDATA_QUERY2W`) and its
//!   `EVERYTHING_IPC_LIST2` reply.
//!
//! Nothing here understands Arke's query syntax, filters or ranking: [`crate::everything_query`]
//! translates `iq::Query` into Everything's search string and filters the items that come back.
//! Every call blocks on Win32 (a message wait, the service control manager, a process start), so
//! callers run it on a background thread; this module starts none of its own.
//!
//! Layouts and values come from the official `everything_ipc.h` (IPC2, Everything 1.4.1 and
//! later). The SDK packs its structs to one byte, so the reply is decoded by copying fields out at
//! checked offsets, little-endian, never by reinterpreting the buffer.

use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ELEVATION_REQUIRED, ERROR_SUCCESS, ERROR_TIMEOUT, GetLastError, HINSTANCE,
    HWND, LPARAM, LRESULT, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
    QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS_PROCESS,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, HCURSOR, HICON, HWND_MESSAGE, MSG, MSGFLT_ALLOW, MsgWaitForMultipleObjects,
    PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW, SMTO_ABORTIFHUNG, SW_HIDE,
    SendMessageTimeoutW, UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA,
    WNDCLASS_STYLES, WNDCLASSW,
};
use windows::core::PCWSTR;

/// Everything's IPC window for its default instance: Everything 1.4, and 1.5 without a named
/// instance (`EVERYTHING_IPC_WNDCLASSW`).
const WNDCLASS_DEFAULT: &str = "EVERYTHING_TASKBAR_NOTIFICATION";

/// Everything 1.5 alpha's IPC window, for its `1.5a` instance.
const WNDCLASS_15A: &str = "EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)";

/// The Everything service of the default instance: the elevated helper that reads the MFT.
const SERVICE_DEFAULT: &str = "Everything";

/// The Everything service of the `1.5a` instance.
const SERVICE_15A: &str = "Everything (1.5a)";

/// `EVERYTHING_WM_IPC`: the message Everything's notification window answers.
const WM_IPC: u32 = 0x0400; // WM_USER

/// `EVERYTHING_IPC_IS_DB_LOADED`: nonzero once Everything's database is loaded.
const IPC_IS_DB_LOADED: usize = 401;

/// `EVERYTHING_IPC_COPYDATA_QUERY2W`: an IPC2 query with Unicode text, as `WM_COPYDATA`'s
/// `dwData`.
const COPYDATA_QUERY2W: usize = 18;

/// `EVERYTHING_IPC_SORT_NAME_ASCENDING`, the sort with no cost in Everything.
pub(crate) const SORT_NAME_ASCENDING: u32 = 1;

/// `EVERYTHING_IPC_SORT_DATE_MODIFIED_DESCENDING`, for queries with filters and no name text.
pub(crate) const SORT_DATE_MODIFIED_DESCENDING: u32 = 14;

/// `EVERYTHING_IPC_MATCHCASE | _MATCHWHOLEWORD | _MATCHPATH`: everything off. The IPC flags take
/// precedence over the user's own Everything options, so Arke's results don't change with them.
const SEARCH_FLAGS: u32 = 0;

/// `EVERYTHING_IPC_QUERY2_REQUEST_NAME`: the item's name, as UTF-16 with a length prefix.
const REQUEST_NAME: u32 = 0x0000_0001;
/// `EVERYTHING_IPC_QUERY2_REQUEST_PATH`.
const REQUEST_PATH: u32 = 0x0000_0002;
/// `EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME`.
const REQUEST_FULL_PATH_AND_NAME: u32 = 0x0000_0004;
/// `EVERYTHING_IPC_QUERY2_REQUEST_EXTENSION`.
const REQUEST_EXTENSION: u32 = 0x0000_0008;
/// `EVERYTHING_IPC_QUERY2_REQUEST_SIZE`.
const REQUEST_SIZE: u32 = 0x0000_0010;
/// `EVERYTHING_IPC_QUERY2_REQUEST_DATE_CREATED`.
const REQUEST_DATE_CREATED: u32 = 0x0000_0020;
/// `EVERYTHING_IPC_QUERY2_REQUEST_DATE_MODIFIED`.
const REQUEST_DATE_MODIFIED: u32 = 0x0000_0040;
/// `EVERYTHING_IPC_QUERY2_REQUEST_DATE_ACCESSED`.
const REQUEST_DATE_ACCESSED: u32 = 0x0000_0080;
/// `EVERYTHING_IPC_QUERY2_REQUEST_ATTRIBUTES`.
const REQUEST_ATTRIBUTES: u32 = 0x0000_0100;
/// `EVERYTHING_IPC_QUERY2_REQUEST_FILE_LIST_FILE_NAME`.
const REQUEST_FILE_LIST_FILE_NAME: u32 = 0x0000_0200;
/// `EVERYTHING_IPC_QUERY2_REQUEST_RUN_COUNT`.
const REQUEST_RUN_COUNT: u32 = 0x0000_0400;
/// `EVERYTHING_IPC_QUERY2_REQUEST_DATE_RUN`.
const REQUEST_DATE_RUN: u32 = 0x0000_0800;
/// `EVERYTHING_IPC_QUERY2_REQUEST_DATE_RECENTLY_CHANGED`.
const REQUEST_DATE_RECENTLY_CHANGED: u32 = 0x0000_1000;
/// `EVERYTHING_IPC_QUERY2_REQUEST_HIGHLIGHTED_NAME`.
const REQUEST_HIGHLIGHTED_NAME: u32 = 0x0000_2000;
/// `EVERYTHING_IPC_QUERY2_REQUEST_HIGHLIGHTED_PATH`.
const REQUEST_HIGHLIGHTED_PATH: u32 = 0x0000_4000;
/// `EVERYTHING_IPC_QUERY2_REQUEST_HIGHLIGHTED_FULL_PATH_AND_NAME`.
const REQUEST_HIGHLIGHTED_FULL_PATH_AND_NAME: u32 = 0x0000_8000;

/// Every request flag the SDK documents: the reply's own flags may name fields Arke didn't ask
/// for, whose position is only known for these.
const KNOWN_FLAGS: u32 = REQUEST_NAME
    | REQUEST_PATH
    | REQUEST_FULL_PATH_AND_NAME
    | REQUEST_EXTENSION
    | REQUEST_SIZE
    | REQUEST_DATE_CREATED
    | REQUEST_DATE_MODIFIED
    | REQUEST_DATE_ACCESSED
    | REQUEST_ATTRIBUTES
    | REQUEST_FILE_LIST_FILE_NAME
    | REQUEST_RUN_COUNT
    | REQUEST_DATE_RUN
    | REQUEST_DATE_RECENTLY_CHANGED
    | REQUEST_HIGHLIGHTED_NAME
    | REQUEST_HIGHLIGHTED_PATH
    | REQUEST_HIGHLIGHTED_FULL_PATH_AND_NAME;

/// What every query asks for: the whole path in one string, size, date modified, and the
/// attributes Arke filters hidden items by without touching the disk.
const REQUEST_FLAGS: u32 =
    REQUEST_FULL_PATH_AND_NAME | REQUEST_SIZE | REQUEST_DATE_MODIFIED | REQUEST_ATTRIBUTES;

/// `EVERYTHING_IPC_FOLDER`: the item is a folder (it's a file otherwise).
const ITEM_FOLDER: u32 = 0x0000_0001;

/// `EVERYTHING_IPC_QUERY2`'s fixed part: seven `DWORD`s, then the search text.
const QUERY2_HEADER: usize = 28;

/// `EVERYTHING_IPC_LIST2`'s fixed part: `totitems`, `numitems`, `offset`, `request_flags`,
/// `sort_type`.
const LIST2_HEADER: usize = 20;

/// `EVERYTHING_IPC_ITEM2`: `flags` and `data_offset`.
const ITEM2_SIZE: usize = 8;

/// How long Everything has to answer a query. Everything answers from its own index, so this is
/// only ever reached by a client that stopped responding.
const QUERY_TIMEOUT_MS: u32 = 5_000;

/// How long a probe waits for Everything's `EVERYTHING_IPC_IS_DB_LOADED` answer.
const PROBE_TIMEOUT_MS: u32 = 500;

/// A reply larger than this isn't an Everything list: the window procedure refuses to copy it.
const MAX_REPLY_BYTES: usize = 64 * 1024 * 1024;

/// Most bytes a service configuration may take; anything larger isn't a service Arke reads.
const MAX_CONFIG_BYTES: u32 = 64 * 1024;

/// How long a start keeps Arke from trying the same variant again: searches run per keystroke and
/// would otherwise start Everything over and over.
const LAUNCH_COOLDOWN: Duration = Duration::from_secs(60);

/// Which Everything a client or service belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EverythingVariant {
    /// Everything 1.4, and Everything 1.5 running as its default (unnamed) instance.
    V14,
    /// Everything 1.5 alpha's default `1.5a` instance.
    V15a,
}

impl EverythingVariant {
    /// Both variants, in the order they are tried: a live 1.4 client wins over 1.5a.
    const ALL: [Self; 2] = [Self::V14, Self::V15a];

    /// The window class its client answers IPC on.
    const fn window_class(self) -> &'static str {
        match self {
            Self::V14 => WNDCLASS_DEFAULT,
            Self::V15a => WNDCLASS_15A,
        }
    }

    /// The name of its Windows service.
    const fn service_name(self) -> &'static str {
        match self {
            Self::V14 => SERVICE_DEFAULT,
            Self::V15a => SERVICE_15A,
        }
    }

    /// The arguments that start its client silently into the tray. 1.5a is a named instance, so
    /// its client needs `-instance` as well; passing it for an installed 1.5a is harmless.
    const fn startup_args(self) -> &'static str {
        match self {
            Self::V14 => "-startup",
            Self::V15a => "-instance \"1.5a\" -startup",
        }
    }

    /// Its slot in [`LaunchTracker`]'s per-variant table.
    const fn index(self) -> usize {
        match self {
            Self::V14 => 0,
            Self::V15a => 1,
        }
    }
}

/// One item Everything returned, as the SDK's `EVERYTHING_IPC_ITEM2` data describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EverythingItem {
    /// Full path and name.
    pub(crate) path: PathBuf,
    /// Whether it is a folder (`EVERYTHING_IPC_FOLDER`).
    pub(crate) is_dir: bool,
    /// Size in bytes; 0 for folders, which Everything doesn't size.
    pub(crate) size: u64,
    /// Date modified; `None` when Everything reports it as unknown.
    pub(crate) modified: Option<SystemTime>,
    /// Windows file attributes, so Arke filters hidden items without touching the disk.
    pub(crate) attributes: u32,
}

/// An Everything client whose IPC window answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LiveIpc {
    /// Which Everything this is.
    pub(crate) variant: EverythingVariant,
    /// Whether its database is loaded (`EVERYTHING_IPC_IS_DB_LOADED`). Until it is, queries
    /// return nothing while Everything reads its volumes.
    pub(crate) db_loaded: bool,
}

/// An installed Everything service, and the client program that goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ServiceInfo {
    /// Which Everything this service belongs to.
    pub(crate) variant: EverythingVariant,
    /// The client program, parsed from the service's configured image path.
    pub(crate) exe: PathBuf,
    /// Whether the service is running (`SERVICE_RUNNING`, or `SERVICE_START_PENDING`).
    pub(crate) running: bool,
}

/// What a probe found on this PC.
#[derive(Clone, Debug, Default)]
pub(crate) struct Probe {
    /// The first client that answers, in [`EverythingVariant::ALL`] order, if any.
    pub(crate) live: Option<LiveIpc>,
    /// Every installed service, in the same order.
    pub(crate) services: Vec<ServiceInfo>,
}

/// One Everything query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QueryRequest {
    /// The client to ask: a live one, from [`Probe::live`].
    pub(crate) live: LiveIpc,
    /// The text, in Everything's own search syntax.
    pub(crate) query: String,
    /// Results at most. `EVERYTHING_IPC_ALLRESULTS` (`0xFFFF_FFFF`) asks for all of them.
    pub(crate) max_results: u32,
    /// One of Everything's sort types, e.g. [`SORT_NAME_ASCENDING`].
    pub(crate) sort: u32,
}

/// Why an Everything client could not be started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum LaunchError {
    /// Nothing of that variant is installed, so there is no program to start.
    #[error("Everything {0:?} is not installed as a service")]
    NotInstalled(EverythingVariant),
    /// The client is set to run as administrator, so starting it would show a UAC prompt.
    #[error("starting Everything needs elevation (error {0})")]
    ElevationRequired(u32),
    /// `CreateProcessW` failed with this Windows error code.
    #[error("cannot start Everything (error {0})")]
    Spawn(u32),
}

/// Why a query returned no items.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum QueryError {
    /// No client of that variant answers: not installed, not started, or started elevated
    /// (Windows blocks Arke's message, which is never worked around).
    #[error("no Everything client answers for {0:?}")]
    NoWindow(EverythingVariant),
    /// Everything did not answer in time.
    #[error("Everything did not answer in time")]
    Timeout,
    /// Everything refused the message, or the call to send it failed.
    #[error("the Everything IPC call failed")]
    IpcFailed,
    /// The reply is not the `EVERYTHING_IPC_LIST2` layout the SDK documents.
    #[error("cannot read Everything's reply: {0}")]
    Decode(&'static str),
}

/// Everything as Arke uses it: what this PC has, a silent start, and one query.
///
/// Implemented by [`WinEverything`] (real Win32) and by stand-ins in tests. Every method blocks,
/// so callers use a background thread; which thread, and what to do when a call fails, is the
/// caller's decision.
pub(crate) trait Backend: Send + Sync {
    /// Which clients and services this PC has.
    fn probe(&self) -> Probe;

    /// Starts the installed client of `variant` silently, without a window and without UAC.
    fn launch(&self, variant: EverythingVariant) -> Result<(), LaunchError>;

    /// Runs one query and returns Everything's items, unsorted and unfiltered.
    fn query(&self, request: &QueryRequest) -> Result<Vec<EverythingItem>, QueryError>;
}

/// The real client: Win32 IPC, the service control manager, and `CreateProcessW`.
pub(crate) struct WinEverything;

impl Backend for WinEverything {
    fn probe(&self) -> Probe {
        Probe {
            live: EverythingVariant::ALL.into_iter().find_map(live_ipc),
            services: installed_services(),
        }
    }

    fn launch(&self, variant: EverythingVariant) -> Result<(), LaunchError> {
        let Some(service) = installed_services()
            .into_iter()
            .find(|service| service.variant == variant)
        else {
            return Err(LaunchError::NotInstalled(variant));
        };
        spawn_hidden(&service.exe, variant)
    }

    fn query(&self, request: &QueryRequest) -> Result<Vec<EverythingItem>, QueryError> {
        let everything =
            ipc_window(request.live.variant).ok_or(QueryError::NoWindow(request.live.variant))?;
        let reply = ReplyWindow::open(next_reply_id())?;
        let mut packet = query_packet(request, reply.window, reply.id)?;
        let copy = COPYDATASTRUCT {
            dwData: COPYDATA_QUERY2W,
            cbData: u32::try_from(packet.len())
                .ok()
                .ok_or(QueryError::IpcFailed)?,
            lpData: packet.as_mut_ptr().cast(),
        };
        let mut answer = 0usize;
        // SAFETY: the reply window lives until `reply` drops, and the packet and the
        // COPYDATASTRUCT pointing at it live until this call returns, which is as long as
        // Everything reads them. The wait is bounded, and Everything answers on this thread's
        // window procedure.
        let sent = unsafe {
            SendMessageTimeoutW(
                everything,
                WM_COPYDATA,
                WPARAM(reply.window.0 as usize),
                LPARAM((&raw const copy) as isize),
                SMTO_ABORTIFHUNG,
                QUERY_TIMEOUT_MS,
                Some(&raw mut answer),
            )
        };
        if sent.0 == 0 {
            // SAFETY: reads this thread's last error, which the call above set.
            let code = unsafe { GetLastError() };
            log::info!(
                "Everything does not answer a query ({:?}, error {})",
                request.live.variant,
                code.0
            );
            return Err(send_error(code));
        }
        if answer == 0 {
            return Err(QueryError::IpcFailed);
        }
        let data = reply
            .wait(Duration::from_millis(u64::from(QUERY_TIMEOUT_MS)))
            .ok_or(QueryError::Timeout)?;
        decode_list2(&data).map(|decoded| decoded.items)
    }
}

/// What a send that returned nothing means: only a timeout is a timeout. Everything running
/// elevated without its service is refused by UIPI, which no unelevated client gets past (PRD R2:
/// an IPC failure, never worked around), and so is a window that went away.
fn send_error(code: WIN32_ERROR) -> QueryError {
    if code == ERROR_TIMEOUT || code == ERROR_SUCCESS {
        QueryError::Timeout
    } else {
        QueryError::IpcFailed
    }
}

/// How long a variant was last started, so a burst of searches starts it once.
#[derive(Debug, Default)]
pub(crate) struct LaunchTracker {
    /// Last attempt per variant, by [`EverythingVariant::index`].
    last: [Option<Instant>; 2],
}

impl LaunchTracker {
    /// Whether `variant` may be started now: never tried, or its cooldown passed.
    pub(crate) fn can_try(&self, variant: EverythingVariant, now: Instant) -> bool {
        self.last
            .get(variant.index())
            .copied()
            .flatten()
            .is_none_or(|last| now.saturating_duration_since(last) >= LAUNCH_COOLDOWN)
    }

    /// Records a start attempt of `variant` at `now`, whether or not it worked.
    pub(crate) fn record(&mut self, variant: EverythingVariant, now: Instant) {
        if let Some(slot) = self.last.get_mut(variant.index()) {
            *slot = Some(now);
        }
    }

    /// Forgets every attempt, for a retry the user asked for.
    pub(crate) const fn reset(&mut self) {
        self.last = [None; 2];
    }
}

/// `text` as NUL-terminated UTF-16, as Win32 wants its strings.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `path` as NUL-terminated UTF-16, keeping every unit of a name that isn't valid Unicode.
fn wide_os(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// The window of `variant`'s Everything client, when it runs.
fn ipc_window(variant: EverythingVariant) -> Option<HWND> {
    let class = wide(variant.window_class());
    // SAFETY: the class name is NUL-terminated; the window is only messaged by its caller.
    unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }.ok()
}

/// The IPC state of `variant`'s client: `None` when no window exists, or when it doesn't answer
/// (a client running as administrator can't be messaged by an unelevated Arke).
fn live_ipc(variant: EverythingVariant) -> Option<LiveIpc> {
    let window = ipc_window(variant)?;
    let mut loaded = 0usize;
    // SAFETY: the window exists; this asks Everything one question and waits at most
    // `PROBE_TIMEOUT_MS` for the answer.
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            WM_IPC,
            WPARAM(IPC_IS_DB_LOADED),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            PROBE_TIMEOUT_MS,
            Some(&raw mut loaded),
        )
    };
    if sent.0 == 0 {
        log::info!(
            "Everything's {:?} window does not answer its IPC message",
            variant
        );
        return None;
    }
    Some(LiveIpc {
        variant,
        db_loaded: loaded != 0,
    })
}

/// An open service handle (the manager or one service), closed on drop.
struct ServiceHandle(SC_HANDLE);

impl Drop for ServiceHandle {
    fn drop(&mut self) {
        // SAFETY: self.0 is a handle this module opened and hasn't closed yet.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// Every installed Everything service, in [`EverythingVariant::ALL`] order.
fn installed_services() -> Vec<ServiceInfo> {
    // SAFETY: asks for connect access only; the handle is owned by the guard.
    let Ok(manager) = (unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }) else {
        log::info!("cannot open the service control manager to look for Everything");
        return Vec::new();
    };
    let manager = ServiceHandle(manager);
    let mut services = Vec::new();
    let mut buffer = Vec::new();
    for variant in EverythingVariant::ALL {
        let name = wide(variant.service_name());
        // SAFETY: the name is NUL-terminated and the manager handle is open; this asks for read
        // access only.
        let Ok(service) = (unsafe {
            OpenServiceW(
                manager.0,
                PCWSTR(name.as_ptr()),
                SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
            )
        }) else {
            continue;
        };
        let service = ServiceHandle(service);
        let Some(image) = service_image(&service, &mut buffer) else {
            log::warn!(
                "cannot read the image path of the service {}",
                variant.service_name()
            );
            continue;
        };
        let Some(exe) = parse_service_image_path(&image) else {
            log::warn!(
                "the image path of the service {} names no program: {image}",
                variant.service_name()
            );
            continue;
        };
        services.push(ServiceInfo {
            variant,
            exe,
            running: service_running(&service),
        });
    }
    services
}

/// The image path a service is configured with, read with `QueryServiceConfigW`'s two-call size
/// pattern into `buffer`, which both services reuse.
fn service_image(service: &ServiceHandle, buffer: &mut Vec<u64>) -> Option<String> {
    let mut needed = 0u32;
    // SAFETY: the first call only asks how many bytes the configuration needs.
    let _ = unsafe { QueryServiceConfigW(service.0, None, 0, &raw mut needed) };
    if needed == 0 || needed > MAX_CONFIG_BYTES {
        return None;
    }
    let words = usize::try_from(needed).ok()?.div_ceil(8).max(buffer.len());
    buffer.resize(words, 0);
    let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: `buffer` is at least `needed` bytes long and word aligned, which is what the API
    // asks for; the strings it returns point into the same buffer.
    let read = unsafe { QueryServiceConfigW(service.0, Some(config), needed, &raw mut needed) };
    if read.is_err() {
        return None;
    }
    // SAFETY: the call succeeded, so `config` points at a QUERY_SERVICE_CONFIGW in `buffer`.
    let image = unsafe { (*config).lpBinaryPathName.to_string() }.ok()?;
    Some(image)
}

/// The program a service's configured image path names: Everything installs them as
/// `"C:\Program Files\Everything\Everything.exe" -svc`, and a hand-made service may be unquoted.
/// The path has to name an existing file, which keeps a path with spaces from being cut short.
fn parse_service_image_path(image: &str) -> Option<PathBuf> {
    let image = image.trim();
    if let Some(rest) = image.strip_prefix('"') {
        let end = rest.find('"')?;
        let exe = PathBuf::from(&rest[..end]);
        return exe.is_file().then_some(exe);
    }
    // Unquoted, so the program name ends at a space or at the end. A path with spaces is
    // ambiguous, and the shortest prefix that is a file is the program name: anything after it
    // is arguments.
    let mut ends: Vec<usize> = image
        .char_indices()
        .filter(|(_, character)| character.is_whitespace())
        .map(|(at, _)| at)
        .collect();
    ends.push(image.len());
    ends.into_iter().find_map(|end| {
        let exe = PathBuf::from(image[..end].trim_end());
        exe.is_file().then_some(exe)
    })
}

/// Whether `service` is running: started, or on its way (Everything answers from memory then).
fn service_running(service: &ServiceHandle) -> bool {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    // SAFETY: the buffer is exactly one SERVICE_STATUS_PROCESS and is only written until the call
    // returns; `needed` is a valid out parameter.
    let read = unsafe {
        let bytes = std::slice::from_raw_parts_mut(
            (&raw mut status).cast::<u8>(),
            std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
        );
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            Some(bytes),
            &raw mut needed,
        )
    };
    read.is_ok()
        && (status.dwCurrentState == SERVICE_RUNNING
            || status.dwCurrentState == SERVICE_START_PENDING)
}

/// The command line for a silent start: the program name quoted, then the instance flag (1.5a)
/// and `-startup`, which loads the database and stays in the tray instead of opening a window.
fn launch_command(exe: &Path, variant: EverythingVariant) -> Vec<u16> {
    let mut line = Vec::with_capacity(exe.as_os_str().len() + variant.startup_args().len() + 4);
    line.push(u16::from(b'"'));
    line.extend(exe.as_os_str().encode_wide());
    line.push(u16::from(b'"'));
    line.push(u16::from(b' '));
    line.extend(variant.startup_args().encode_utf16());
    line.push(0);
    line
}

/// Starts `exe` hidden, in its own folder, without waiting for it: Everything keeps running in the
/// tray, and its service does the privileged reading, so the client needs no admin. A client that
/// is set to run as administrator fails with `ERROR_ELEVATION_REQUIRED`, which is reported rather
/// than bypassed (never through UAC).
fn spawn_hidden(exe: &Path, variant: EverythingVariant) -> Result<(), LaunchError> {
    let application = wide_os(exe);
    let mut command_line = launch_command(exe, variant);
    let directory = exe.parent().map(wide_os);
    let startup = STARTUPINFOW {
        cb: u32::try_from(std::mem::size_of::<STARTUPINFOW>()).unwrap_or(0),
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_HIDE.0 as u16,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: both strings are NUL-terminated and outlive the call, `startup` is filled in as the
    // API requires, `directory` is NUL-terminated (or null without one), and `info` is a valid
    // out pointer for the two handles.
    let created = unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(windows::core::PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            directory
                .as_deref()
                .map_or(PCWSTR::null(), |dir| PCWSTR(dir.as_ptr())),
            &raw const startup,
            &raw mut info,
        )
    };
    if let Err(error) = created {
        let code = WIN32_ERROR::from_error(&error).map_or(0, |code| code.0);
        log::warn!("cannot start {} ({error})", exe.display());
        return Err(if code == ERROR_ELEVATION_REQUIRED.0 {
            LaunchError::ElevationRequired(code)
        } else {
            LaunchError::Spawn(code)
        });
    }
    // SAFETY: both handles came from the call above and are closed once, here; the process runs
    // on its own in the tray.
    unsafe {
        let _ = CloseHandle(info.hThread);
        let _ = CloseHandle(info.hProcess);
    }
    log::info!("started {} hidden", exe.display());
    Ok(())
}

/// The `reply_copydata_message` of a query: a counter, so a late reply to an earlier query is
/// ignored instead of being taken for this one.
fn next_reply_id() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The per-query state the reply window's procedure fills in: the id Everything echoes back, and
/// the bytes it sent.
struct ReplySlot {
    /// The reply window, as an `isize` so the table needs no Windows handle type.
    window: isize,
    /// The `reply_copydata_message` of the query that opened the window.
    id: u32,
    /// Everything's reply, once it arrived.
    data: Option<Vec<u8>>,
}

/// The reply slots of the queries in flight. Windows calls [`reply_wndproc`] on this thread inside
/// `SendMessageTimeoutW`'s wait, so it can reach nothing but a module-level table; one entry per
/// query (a handful at most), found by window.
static REPLY_SLOTS: parking_lot::Mutex<Vec<ReplySlot>> = parking_lot::Mutex::new(Vec::new());

/// Everything's reply to a query, as `WM_COPYDATA`.
unsafe extern "system" fn reply_wndproc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message != WM_COPYDATA {
        // SAFETY: the default handler is where every message this window has no part in goes.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    // SAFETY: `WM_COPYDATA` carries a COPYDATASTRUCT that is valid for the length of this call,
    // as the message is defined; it is only read here.
    let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
    if copy.lpData.is_null() {
        return LRESULT(0);
    }
    let Ok(len) = usize::try_from(copy.cbData) else {
        return LRESULT(0);
    };
    if len > MAX_REPLY_BYTES {
        log::warn!("Everything sent a {len} byte reply, which is not a list");
        return LRESULT(0);
    }
    // SAFETY: Everything sends `cbData` bytes at `lpData` for the length of this call, and the
    // bound above keeps the copy a list-sized one.
    let data = unsafe { std::slice::from_raw_parts(copy.lpData.cast::<u8>(), len) };
    let Some(id) = u32::try_from(copy.dwData).ok() else {
        return LRESULT(0);
    };
    let stored = {
        let mut slots = REPLY_SLOTS.lock();
        match slots
            .iter_mut()
            .find(|slot| slot.window == window.0 as isize && slot.id == id)
        {
            Some(slot) => {
                slot.data = Some(data.to_vec());
                true
            }
            None => false,
        }
    };
    if stored { LRESULT(1) } else { LRESULT(0) }
}

/// The message-only window Everything answers to, destroyed on drop together with its class.
struct ReplyWindow {
    /// The window Everything sends `WM_COPYDATA` to.
    window: HWND,
    /// `reply_copydata_message` of this query; a reply carrying another value is a stale one.
    id: u32,
    /// The class name, NUL-terminated for `UnregisterClassW`.
    class: Vec<u16>,
    /// The module the class was registered against.
    instance: HINSTANCE,
}

impl ReplyWindow {
    /// Creates the window for query `id`, with a class of its own: queries may run on several
    /// threads at once, and a class can only be registered once.
    fn open(id: u32) -> Result<Self, QueryError> {
        // SAFETY: asks for this process's module handle, which nothing owns.
        let instance = match unsafe { GetModuleHandleW(None) } {
            Ok(instance) => instance,
            Err(error) => {
                log::warn!("cannot find Arke's module for Everything's reply window: {error}");
                return Err(QueryError::IpcFailed);
            }
        };
        let instance = HINSTANCE(instance.0);
        let class = wide(&format!("ArkeEverythingReply{id}"));
        let description = WNDCLASSW {
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(reply_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: HICON::default(),
            hCursor: HCURSOR::default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class.as_ptr()),
        };
        // SAFETY: the class name is NUL-terminated and lives until the drop unregisters it.
        if unsafe { RegisterClassW(&raw const description) } == 0 {
            return Err(QueryError::IpcFailed);
        }
        // SAFETY: the class is registered; a message-only window needs no size, style or menu,
        // and `HWND_MESSAGE` makes it reachable only by messages sent to it.
        let created = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class.as_ptr()),
                PCWSTR(class.as_ptr()),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance),
                None,
            )
        };
        let Ok(window) = created else {
            log::warn!("cannot create Everything's reply window");
            // SAFETY: the class was registered just above, against this instance.
            let _ = unsafe { UnregisterClassW(PCWSTR(class.as_ptr()), Some(instance)) };
            return Err(QueryError::IpcFailed);
        };
        // SAFETY: the window was just created; allowing one more message through the filter
        // changes nothing else (the same call es.exe makes).
        let _ = unsafe { ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None) };
        REPLY_SLOTS.lock().push(ReplySlot {
            window: window.0 as isize,
            id,
            data: None,
        });
        Ok(Self {
            window,
            id,
            class,
            instance,
        })
    }

    /// Everything's reply, once the send returned; `None` when it never arrived.
    fn take(&self) -> Option<Vec<u8>> {
        let mut slots = REPLY_SLOTS.lock();
        let data = slots
            .iter_mut()
            .find(|slot| slot.window == self.window.0 as isize && slot.id == self.id)
            .and_then(|slot| slot.data.take());
        drop(slots);
        data
    }

    /// Everything's reply, waiting up to `timeout` for it. Everything posts the reply to the
    /// query thread, so it is only handed to the window procedure while this thread pumps its
    /// queue: nothing arrives by simply waiting for the send (checked against 1.4, which answers
    /// with `WM_COPYDATA` once the sending thread looks for messages).
    fn wait(&self, timeout: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(data) = self.take() {
                return Some(data);
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            let mut message = MSG::default();
            // SAFETY: `message` is a valid out pointer, and the window outlives this call. Only
            // this thread's messages are read, and the reply is one of them.
            let queued = unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool();
            if queued {
                // SAFETY: the message was just taken from this thread's queue.
                unsafe { DispatchMessageW(&raw const message) };
            }
            // A message sent to the window (rather than posted) is already handed to the window
            // procedure inside `PeekMessageW`, so the reply may be stored either way.
            if let Some(data) = self.take() {
                return Some(data);
            }
            if !queued {
                // Nothing to read: sleep until this thread has a message, or the time is up.
                let millis = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).max(1);
                // SAFETY: no handles are waited for, so this waits only for this thread's queue.
                unsafe { MsgWaitForMultipleObjects(None, false, millis, QS_ALLINPUT) };
            }
        }
    }
}

impl Drop for ReplyWindow {
    fn drop(&mut self) {
        // The slot goes first: a late reply must not find a window whose handle Windows may
        // already have reused.
        REPLY_SLOTS
            .lock()
            .retain(|slot| slot.window != self.window.0 as isize || slot.id != self.id);
        // SAFETY: the window was created by this struct and is destroyed once, here.
        let _ = unsafe { DestroyWindow(self.window) };
        // SAFETY: the class was registered by this struct, against this instance.
        let _ = unsafe { UnregisterClassW(PCWSTR(self.class.as_ptr()), Some(self.instance)) };
    }
}

/// The `EVERYTHING_IPC_QUERY2` a query sends: seven `DWORD`s, then the NUL-terminated UTF-16
/// search text.
fn query_packet(request: &QueryRequest, window: HWND, id: u32) -> Result<Vec<u8>, QueryError> {
    let window = u32::try_from(window.0 as usize)
        .ok()
        .ok_or(QueryError::IpcFailed)?;
    let mut packet = Vec::with_capacity(QUERY2_HEADER + request.query.len() * 2 + 2);
    for field in [
        window,
        id,
        SEARCH_FLAGS,
        0,
        request.max_results,
        REQUEST_FLAGS,
        request.sort,
    ] {
        packet.extend(field.to_le_bytes());
    }
    for unit in request.query.encode_utf16() {
        packet.extend(unit.to_le_bytes());
    }
    packet.extend([0u8, 0]);
    Ok(packet)
}

/// A decoded `EVERYTHING_IPC_LIST2` reply.
#[derive(Debug, PartialEq, Eq)]
struct ListDecoded {
    /// The items this reply carries.
    items: Vec<EverythingItem>,
}

/// `u32` at `at` of `data`, little-endian, when the buffer is long enough.
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    let bytes: [u8; 4] = data.get(at..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// The reply is shorter than the layout it claims.
const fn truncated() -> QueryError {
    QueryError::Decode("the reply is truncated")
}

/// Decodes an `EVERYTHING_IPC_LIST2` reply: the header, its `EVERYTHING_IPC_ITEM2` table, and each
/// item's data at its own offset. Every read is bounds checked, and the fields of one item are read
/// in the order the SDK documents, skipping the ones the reply's flags don't name.
fn decode_list2(data: &[u8]) -> Result<ListDecoded, QueryError> {
    // The header's match total is read only so a short header is caught: this reply stops at
    // `max_results`, and Arke caps and reranks what it keeps itself.
    let _total = u32_at(data, 0).ok_or_else(truncated)?;
    let count = u32_at(data, 4).ok_or_else(truncated)?;
    let request_flags = u32_at(data, 12).ok_or_else(truncated)?;
    if request_flags & !KNOWN_FLAGS != 0 {
        return Err(QueryError::Decode(
            "the reply names fields Arke doesn't know",
        ));
    }
    let count = count as usize;
    let table_end = count
        .checked_mul(ITEM2_SIZE)
        .and_then(|bytes| bytes.checked_add(LIST2_HEADER))
        .ok_or_else(truncated)?;
    if table_end > data.len() {
        return Err(QueryError::Decode(
            "the reply has more items than it carries",
        ));
    }
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let at = LIST2_HEADER + index * ITEM2_SIZE;
        let flags = u32_at(data, at).ok_or_else(truncated)?;
        let offset = u32_at(data, at + 4).ok_or_else(truncated)?;
        items.push(decode_item(data, flags, offset, request_flags)?);
    }
    Ok(ListDecoded { items })
}

/// One `EVERYTHING_IPC_ITEM2` and the data its `data_offset` points at.
fn decode_item(
    data: &[u8],
    flags: u32,
    offset: u32,
    request_flags: u32,
) -> Result<EverythingItem, QueryError> {
    let is_dir = flags & ITEM_FOLDER != 0;
    let mut read = Cursor::new(data, offset as usize);
    let mut path = None;
    let mut size = 0u64;
    let mut modified = None;
    let mut attributes = 0u32;
    // The SDK's order: the flags' bit order, with each field's layout as `everything_ipc.h`
    // documents it. A field Arke didn't ask for still has to be skipped to reach the next one.
    if request_flags & REQUEST_NAME != 0 {
        read.skip_text()?;
    }
    if request_flags & REQUEST_PATH != 0 {
        read.skip_text()?;
    }
    if request_flags & REQUEST_FULL_PATH_AND_NAME != 0 {
        path = Some(read.text()?);
    }
    if request_flags & REQUEST_EXTENSION != 0 {
        read.skip_text()?;
    }
    if request_flags & REQUEST_SIZE != 0 {
        // A negative size is not a size Everything should have sent.
        size = read.i64()?.try_into().unwrap_or(0);
    }
    if request_flags & REQUEST_DATE_CREATED != 0 {
        read.skip(8)?;
    }
    if request_flags & REQUEST_DATE_MODIFIED != 0 {
        modified = known_filetime(read.u64()?);
    }
    if request_flags & REQUEST_DATE_ACCESSED != 0 {
        read.skip(8)?;
    }
    if request_flags & REQUEST_ATTRIBUTES != 0 {
        attributes = read.u32()?;
    }
    if request_flags & REQUEST_FILE_LIST_FILE_NAME != 0 {
        read.skip_text()?;
    }
    if request_flags & REQUEST_RUN_COUNT != 0 {
        read.skip(4)?;
    }
    if request_flags & REQUEST_DATE_RUN != 0 {
        read.skip(8)?;
    }
    if request_flags & REQUEST_DATE_RECENTLY_CHANGED != 0 {
        read.skip(8)?;
    }
    if request_flags & REQUEST_HIGHLIGHTED_NAME != 0 {
        read.skip_text()?;
    }
    if request_flags & REQUEST_HIGHLIGHTED_PATH != 0 {
        read.skip_text()?;
    }
    if request_flags & REQUEST_HIGHLIGHTED_FULL_PATH_AND_NAME != 0 {
        read.skip_text()?;
    }
    let path = path.ok_or(QueryError::Decode("the reply has no full path"))?;
    Ok(EverythingItem {
        path,
        is_dir,
        // Everything reports folders as size 0; keeping that keeps a folder's "size" from
        // looking like a file's.
        size: if is_dir { 0 } else { size },
        modified,
        attributes,
    })
}

/// A FILETIME as a `SystemTime`: 100 ns ticks since 1601. Everything reports 0 and `u64::MAX` for
/// "unknown", which is `None` here.
fn known_filetime(ticks: u64) -> Option<SystemTime> {
    if ticks == 0 || ticks == u64::MAX {
        return None;
    }
    arke_core::time::system_time_from_filetime(ticks)
}

/// Reads one item's data out of the reply: little-endian, unaligned, past bounds checks.
struct Cursor<'a> {
    /// The whole reply, which the offsets are relative to.
    data: &'a [u8],
    /// Where the next field starts.
    at: usize,
}

impl<'a> Cursor<'a> {
    /// A cursor on `data`, at `at`.
    const fn new(data: &'a [u8], at: usize) -> Self {
        Self { data, at }
    }

    /// The next `len` bytes, advancing past them.
    fn bytes(&mut self, len: usize) -> Result<&'a [u8], QueryError> {
        let end = self.at.checked_add(len).ok_or_else(truncated)?;
        let bytes = self.data.get(self.at..end).ok_or_else(truncated)?;
        self.at = end;
        Ok(bytes)
    }

    /// Skips `len` bytes.
    fn skip(&mut self, len: usize) -> Result<(), QueryError> {
        self.bytes(len).map(|_| ())
    }

    /// A `DWORD`.
    fn u32(&mut self) -> Result<u32, QueryError> {
        let bytes: [u8; 4] = self.bytes(4)?.try_into().ok().ok_or_else(truncated)?;
        Ok(u32::from_le_bytes(bytes))
    }

    /// A `WORD`: one UTF-16 unit of a text field.
    fn u16(&mut self) -> Result<u16, QueryError> {
        let bytes: [u8; 2] = self.bytes(2)?.try_into().ok().ok_or_else(truncated)?;
        Ok(u16::from_le_bytes(bytes))
    }

    /// A `LARGE_INTEGER` or `FILETIME`, as its raw value.
    fn u64(&mut self) -> Result<u64, QueryError> {
        let bytes: [u8; 8] = self.bytes(8)?.try_into().ok().ok_or_else(truncated)?;
        Ok(u64::from_le_bytes(bytes))
    }

    /// A `LARGE_INTEGER` size, which Everything signs.
    fn i64(&mut self) -> Result<i64, QueryError> {
        let bytes: [u8; 8] = self.bytes(8)?.try_into().ok().ok_or_else(truncated)?;
        Ok(i64::from_le_bytes(bytes))
    }

    /// A `DWORD` count of characters, then that many UTF-16 units and their NUL terminator; the
    /// units are kept as they are, so a name that isn't valid Unicode still makes a path.
    fn text(&mut self) -> Result<PathBuf, QueryError> {
        let characters = self.u32()?;
        // Bounded by what the reply holds, so a length prefix that lies can't reserve gigabytes.
        let longest = (self.data.len().saturating_sub(self.at) / 2) as u32;
        let mut units = Vec::with_capacity(characters.min(longest) as usize);
        for _ in 0..characters {
            units.push(self.u16()?);
        }
        if self.u16()? != 0 {
            return Err(QueryError::Decode("a text field has no terminator"));
        }
        Ok(PathBuf::from(std::ffi::OsString::from_wide(&units)))
    }

    /// A text field Arke doesn't keep.
    fn skip_text(&mut self) -> Result<(), QueryError> {
        let characters = self.u32()?;
        let units = (characters as usize)
            .checked_mul(2)
            .and_then(|bytes| bytes.checked_add(2));
        // The units, then the NUL terminator every text field ends with.
        self.skip(units.ok_or_else(truncated)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    /// A `EVERYTHING_IPC_LIST2` reply as Everything sends it: the header, the item table with each
    /// item's offset, then the item data.
    fn reply(request_flags: u32, items: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let count = u32::try_from(items.len()).unwrap();
        let mut data = count.to_le_bytes().to_vec();
        data.extend(count.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        data.extend(request_flags.to_le_bytes());
        data.extend(SORT_NAME_ASCENDING.to_le_bytes());
        let mut at = LIST2_HEADER + items.len() * ITEM2_SIZE;
        for (flags, payload) in items {
            data.extend(flags.to_le_bytes());
            data.extend(u32::try_from(at).unwrap().to_le_bytes());
            at += payload.len();
        }
        for (_, payload) in items {
            data.extend_from_slice(payload);
        }
        data
    }

    /// One text field: a character count, then the text and its NUL terminator.
    fn text(field: &str) -> Vec<u8> {
        let units: Vec<u16> = field.encode_utf16().collect();
        let mut data = u32::try_from(units.len()).unwrap().to_le_bytes().to_vec();
        for unit in units {
            data.extend(unit.to_le_bytes());
        }
        data.extend(0u16.to_le_bytes());
        data
    }

    /// A file's data: full path, size, date modified, attributes.
    fn file(path: &str, size: i64, modified: u64, attributes: u32) -> (u32, Vec<u8>) {
        let mut payload = text(path);
        payload.extend(size.to_le_bytes());
        payload.extend(modified.to_le_bytes());
        payload.extend(attributes.to_le_bytes());
        (0, payload)
    }

    /// A folder's data: the same fields, with the folder flag and no size.
    fn folder(path: &str, modified: u64, attributes: u32) -> (u32, Vec<u8>) {
        let mut payload = text(path);
        payload.extend(0i64.to_le_bytes());
        payload.extend(modified.to_le_bytes());
        payload.extend(attributes.to_le_bytes());
        (ITEM_FOLDER, payload)
    }

    /// A date Everything reports, as FILETIME ticks.
    fn ticks(seconds: u64) -> u64 {
        arke_core::time::filetime_from_system_time(
            SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
        )
        .unwrap()
    }

    #[test]
    fn decodes_files_and_folders() {
        let hidden = 0x2u32;
        let data = reply(
            REQUEST_FLAGS,
            &[
                file(r"C:\Users\me\report.txt", 42, ticks(1_700_000_000), 0x20),
                folder(r"C:\Users\me\Documents", ticks(1_600_000_000), hidden),
            ],
        );
        let decoded = decode_list2(&data).unwrap();
        assert_eq!(decoded.items.len(), 2);
        let report = &decoded.items[0];
        assert_eq!(report.path, PathBuf::from(r"C:\Users\me\report.txt"));
        assert!(!report.is_dir);
        assert_eq!(report.size, 42);
        assert_eq!(
            report.modified,
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        );
        assert_eq!(report.attributes, 0x20);
        let documents = &decoded.items[1];
        assert_eq!(documents.path, PathBuf::from(r"C:\Users\me\Documents"));
        assert!(documents.is_dir);
        assert_eq!(documents.size, 0, "a folder has no size");
        assert_eq!(documents.attributes, hidden);
    }

    /// Everything reports an unknown date as 0 or all ones, which is no date at all.
    #[test]
    fn unknown_dates_stay_empty() {
        let data = reply(
            REQUEST_FLAGS,
            &[file(r"C:\a", 1, 0, 0), file(r"C:\b", 1, u64::MAX, 0)],
        );
        let decoded = decode_list2(&data).unwrap();
        assert_eq!(decoded.items[0].modified, None);
        assert_eq!(decoded.items[1].modified, None);
    }

    /// A reply that carries fields Arke didn't ask for is still read: the flags say which come
    /// first, and everything after them stays where it belongs.
    #[test]
    fn skips_fields_it_did_not_ask_for() {
        let flags = REQUEST_NAME | REQUEST_FULL_PATH_AND_NAME | REQUEST_SIZE | REQUEST_ATTRIBUTES;
        let mut payload = text("report.txt");
        payload.extend(text(r"C:\Users\me\report.txt"));
        payload.extend(42i64.to_le_bytes());
        payload.extend(0x80u32.to_le_bytes());
        let data = reply(flags, &[(0, payload)]);
        let decoded = decode_list2(&data).unwrap();
        assert_eq!(
            decoded.items[0].path,
            PathBuf::from(r"C:\Users\me\report.txt")
        );
        assert_eq!(decoded.items[0].size, 42);
        assert_eq!(decoded.items[0].attributes, 0x80);
        assert_eq!(decoded.items[0].modified, None, "no date was requested");
    }

    /// Bytes past the last item's data are not Arke's to read, and not an error either.
    #[test]
    fn extra_trailing_bytes_are_ignored() {
        let mut data = reply(REQUEST_FLAGS, &[file(r"C:\a", 1, ticks(1), 0)]);
        data.extend_from_slice(b"junk");
        assert_eq!(decode_list2(&data).unwrap().items.len(), 1);
    }

    #[test]
    fn rejects_a_reply_shorter_than_its_header() {
        for len in [0, 1, 19] {
            assert!(decode_list2(&vec![0u8; len]).is_err(), "len {len}");
        }
    }

    #[test]
    fn rejects_more_items_than_it_carries() {
        // Says three items, carries none.
        let mut data = 3u32.to_le_bytes().to_vec();
        data.extend(3u32.to_le_bytes());
        data.extend([0u8; 12]);
        assert_eq!(
            decode_list2(&data),
            Err(QueryError::Decode(
                "the reply has more items than it carries"
            ))
        );
    }

    #[test]
    fn rejects_data_beyond_the_reply() {
        let mut data = reply(REQUEST_FLAGS, &[file(r"C:\a", 1, ticks(1), 0)]);
        let end = data.len();
        // Point the only item at the last byte of the buffer, where no path can be read.
        data[LIST2_HEADER + 4..LIST2_HEADER + 8]
            .copy_from_slice(&u32::try_from(end - 1).unwrap().to_le_bytes());
        assert_eq!(decode_list2(&data), Err(truncated()));
    }

    #[test]
    fn rejects_a_truncated_path() {
        let mut payload = text(r"C:\a");
        payload.truncate(6);
        let data = reply(REQUEST_FLAGS, &[(0, payload)]);
        assert_eq!(decode_list2(&data), Err(truncated()));
    }

    /// A path whose text ends in the middle of a UTF-16 unit can't be read either.
    #[test]
    fn rejects_an_odd_text_length() {
        let mut payload = 1u32.to_le_bytes().to_vec();
        payload.push(b'A');
        let data = reply(REQUEST_FULL_PATH_AND_NAME, &[(0, payload)]);
        assert_eq!(decode_list2(&data), Err(truncated()));
    }

    #[test]
    fn rejects_a_text_without_its_terminator() {
        let mut payload = 1u32.to_le_bytes().to_vec();
        payload.extend(0x41u16.to_le_bytes());
        payload.extend(0x42u16.to_le_bytes());
        let data = reply(REQUEST_FULL_PATH_AND_NAME, &[(0, payload)]);
        assert_eq!(
            decode_list2(&data),
            Err(QueryError::Decode("a text field has no terminator"))
        );
    }

    #[test]
    fn rejects_request_flags_it_does_not_know() {
        let data = reply(0x0001_0000, &[file(r"C:\a", 1, ticks(1), 0)]);
        assert_eq!(
            decode_list2(&data),
            Err(QueryError::Decode(
                "the reply names fields Arke doesn't know"
            ))
        );
    }

    #[test]
    fn rejects_a_reply_without_a_full_path() {
        let data = reply(REQUEST_SIZE, &[(0, 42i64.to_le_bytes().to_vec())]);
        assert_eq!(
            decode_list2(&data),
            Err(QueryError::Decode("the reply has no full path"))
        );
    }

    /// The message Arke sends: seven `DWORD`s, then the UTF-16 search text and its terminator.
    #[test]
    fn query_packet_follows_the_sdk_layout() {
        let request = QueryRequest {
            live: LiveIpc {
                variant: EverythingVariant::V14,
                db_loaded: true,
            },
            query: "report".to_owned(),
            max_results: 2_500,
            sort: SORT_DATE_MODIFIED_DESCENDING,
        };
        let packet = query_packet(&request, HWND(0x1234 as *mut core::ffi::c_void), 7).unwrap();
        assert_eq!(packet.len(), QUERY2_HEADER + 6 * 2 + 2);
        assert_eq!(u32_at(&packet, 0), Some(0x1234), "reply_hwnd");
        assert_eq!(u32_at(&packet, 4), Some(7), "reply_copydata_message");
        assert_eq!(u32_at(&packet, 8), Some(SEARCH_FLAGS), "search_flags");
        assert_eq!(
            u32_at(&packet, 8),
            Some(0),
            "the user's options don't apply"
        );
        assert_eq!(u32_at(&packet, 12), Some(0), "offset");
        assert_eq!(u32_at(&packet, 16), Some(2_500), "max_results");
        assert_eq!(u32_at(&packet, 20), Some(REQUEST_FLAGS));
        assert_eq!(u32_at(&packet, 24), Some(SORT_DATE_MODIFIED_DESCENDING));
        assert_eq!(&packet[QUERY2_HEADER..QUERY2_HEADER + 6], b"r\0e\0p\0");
        assert_eq!(&packet[QUERY2_HEADER + 6..], b"o\0r\0t\0\0\0");
    }

    #[test]
    fn service_image_paths_are_their_program() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Program Files").join("Everything");
        std::fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("Everything.exe");
        std::fs::File::create(&exe).unwrap();
        let quoted = format!("\"{}\" -svc", exe.display());
        assert_eq!(parse_service_image_path(&quoted), Some(exe.clone()));
        let bare = format!("\"{}\"", exe.display());
        assert_eq!(parse_service_image_path(&bare), Some(exe.clone()));
        // Unquoted, with the argument after it.
        let unquoted = format!("{} -svc", exe.display());
        assert_eq!(parse_service_image_path(&unquoted), Some(exe.clone()));
        // Unquoted with spaces in the path, where only the whole path is a file.
        let with_args = format!("{} -instance \"1.5a\" -svc", exe.display());
        assert_eq!(parse_service_image_path(&with_args), Some(exe));
    }

    #[test]
    fn service_image_paths_that_name_no_program_are_none() {
        assert_eq!(parse_service_image_path(""), None);
        assert_eq!(parse_service_image_path("   "), None);
        assert_eq!(
            parse_service_image_path("\"C:\\nope\\Everything.exe\""),
            None
        );
        assert_eq!(
            parse_service_image_path("C:\\nope\\Everything.exe -svc"),
            None
        );
        // A quote with no end.
        assert_eq!(parse_service_image_path("\"C:\\nope\\Everything.exe"), None);
    }

    #[test]
    fn launch_command_starts_a_hidden_client() {
        let exe = Path::new(r"C:\Program Files\Everything\Everything.exe");
        assert_eq!(
            String::from_utf16(&launch_command(exe, EverythingVariant::V14)[..]).unwrap(),
            format!("\"{}\" -startup\0", exe.display())
        );
        assert_eq!(
            String::from_utf16(&launch_command(exe, EverythingVariant::V15a)[..]).unwrap(),
            format!("\"{}\" -instance \"1.5a\" -startup\0", exe.display())
        );
    }

    #[test]
    fn variants_name_their_window_and_service() {
        assert_eq!(
            EverythingVariant::V14.window_class(),
            "EVERYTHING_TASKBAR_NOTIFICATION"
        );
        assert_eq!(
            EverythingVariant::V15a.window_class(),
            "EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)"
        );
        assert_eq!(EverythingVariant::V14.service_name(), "Everything");
        assert_eq!(EverythingVariant::V15a.service_name(), "Everything (1.5a)");
        assert_eq!(
            EverythingVariant::ALL,
            [EverythingVariant::V14, EverythingVariant::V15a]
        );
    }

    /// Everything answers after the send returned, so the reply is only seen while the query
    /// thread pumps its queue — the part a client that just waits gets wrong.
    #[test]
    fn a_reply_is_picked_up_while_the_queue_runs() {
        let Ok(reply_window) = ReplyWindow::open(next_reply_id()) else {
            // No window station to create the reply window in: nothing to pump.
            return;
        };
        let handle = reply_window.window.0 as isize;
        let id = reply_window.id;
        let mut payload = reply(REQUEST_FLAGS, &[file(r"C:\a\b.txt", 1, ticks(0), 0)]);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let window = HWND(handle as *mut std::ffi::c_void);
            let copy = COPYDATASTRUCT {
                dwData: id as usize,
                cbData: u32::try_from(payload.len()).unwrap_or(u32::MAX),
                lpData: payload.as_mut_ptr().cast(),
            };
            // SAFETY: the window lives until the wait below returns, and the payload outlives
            // the send, which returns only once the window procedure has read it.
            unsafe {
                SendMessageW(
                    window,
                    WM_COPYDATA,
                    Some(WPARAM(0)),
                    Some(LPARAM((&raw const copy) as isize)),
                );
            }
        });
        let data = reply_window
            .wait(Duration::from_secs(5))
            .expect("the reply arrives while the queue runs");
        sender.join().unwrap_or(());
        assert_eq!(decode_list2(&data).unwrap().items.len(), 1);
    }

    /// One attempt per variant per cooldown window, and the variants are independent.
    #[test]
    fn launch_tracker_allows_one_attempt_per_window() {
        let start = Instant::now();
        let mut tracker = LaunchTracker::default();
        assert!(tracker.can_try(EverythingVariant::V14, start));
        assert!(
            tracker.can_try(EverythingVariant::V15a, start),
            "independent"
        );
        tracker.record(EverythingVariant::V14, start);
        assert!(!tracker.can_try(EverythingVariant::V14, start));
        assert!(
            tracker.can_try(EverythingVariant::V15a, start),
            "1.5a was not tried"
        );
        let later = start + LAUNCH_COOLDOWN / 2;
        assert!(
            !tracker.can_try(EverythingVariant::V14, later),
            "still waiting"
        );
        let after = start + LAUNCH_COOLDOWN;
        assert!(tracker.can_try(EverythingVariant::V14, after));
        tracker.reset();
        assert!(tracker.can_try(EverythingVariant::V14, start), "reset");
        assert!(tracker.can_try(EverythingVariant::V15a, start), "reset");
    }

    /// The trait is what the tests swap for a stand-in, so it has to stay usable that way.
    #[test]
    fn a_stand_in_can_be_used_as_the_backend() {
        struct StandIn;

        impl Backend for StandIn {
            fn probe(&self) -> Probe {
                Probe {
                    live: Some(LiveIpc {
                        variant: EverythingVariant::V15a,
                        db_loaded: false,
                    }),
                    services: vec![ServiceInfo {
                        variant: EverythingVariant::V15a,
                        exe: PathBuf::from(r"C:\Everything\Everything.exe"),
                        running: true,
                    }],
                }
            }

            fn launch(&self, variant: EverythingVariant) -> Result<(), LaunchError> {
                Err(LaunchError::NotInstalled(variant))
            }

            fn query(&self, request: &QueryRequest) -> Result<Vec<EverythingItem>, QueryError> {
                Err(QueryError::NoWindow(request.live.variant))
            }
        }

        let backend: &dyn Backend = &StandIn;
        let probe = backend.probe();
        let live = probe.live.unwrap();
        assert_eq!(live.variant, EverythingVariant::V15a);
        assert!(!live.db_loaded);
        assert_eq!(
            probe.services[0].exe,
            PathBuf::from(r"C:\Everything\Everything.exe")
        );
        assert!(probe.services[0].running);
        assert_eq!(
            backend.launch(EverythingVariant::V14),
            Err(LaunchError::NotInstalled(EverythingVariant::V14))
        );
        let request = QueryRequest {
            live,
            query: "a".to_owned(),
            max_results: 1,
            sort: SORT_NAME_ASCENDING,
        };
        assert_eq!(
            backend.query(&request),
            Err(QueryError::NoWindow(EverythingVariant::V15a))
        );
    }

    /// The real client answers on this PC without starting anything: a probe always returns, and a
    /// query only goes out when an Everything client already listens.
    #[test]
    fn the_real_backend_answers_without_starting_anything() {
        let backend = WinEverything;
        let probe = backend.probe();
        for service in &probe.services {
            assert!(service.exe.is_file(), "{}", service.exe.display());
        }
        if let Some(live) = probe.live {
            let request = QueryRequest {
                live,
                query: "arke".to_owned(),
                max_results: 1,
                sort: SORT_NAME_ASCENDING,
            };
            // Answers, refuses, or times out: what matters is that the call returns.
            let _ = backend.query(&request);
        }
    }

    /// Every error reads as a sentence, which is what the log lines rely on.
    #[test]
    fn errors_explain_themselves() {
        assert_eq!(
            LaunchError::NotInstalled(EverythingVariant::V14).to_string(),
            "Everything V14 is not installed as a service"
        );
        assert_eq!(
            LaunchError::ElevationRequired(740).to_string(),
            "starting Everything needs elevation (error 740)"
        );
        assert_eq!(
            LaunchError::Spawn(2).to_string(),
            "cannot start Everything (error 2)"
        );
        assert_eq!(
            QueryError::NoWindow(EverythingVariant::V15a).to_string(),
            "no Everything client answers for V15a"
        );
        assert_eq!(
            QueryError::Timeout.to_string(),
            "Everything did not answer in time"
        );
        assert_eq!(
            QueryError::IpcFailed.to_string(),
            "the Everything IPC call failed"
        );
        assert_eq!(
            QueryError::Decode("x").to_string(),
            "cannot read Everything's reply: x"
        );
        // A timeout stays a timeout; a refused message is the IPC failure R2 names (UIPI).
        assert_eq!(send_error(ERROR_TIMEOUT), QueryError::Timeout);
        assert_eq!(send_error(ERROR_ACCESS_DENIED), QueryError::IpcFailed);
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A scriptable Everything for tests: probes, the silent start and queries answer from a
    //! script, and what the app asked is recorded. Kept next to [`Backend`] so the state machine
    //! tests in `global_search` and the GPUI tests can share it.

    use std::collections::VecDeque;
    use std::path::PathBuf;

    use parking_lot::Mutex;

    use super::{
        Backend, EverythingItem, EverythingVariant, LaunchError, LiveIpc, Probe, QueryError,
        QueryRequest, ServiceInfo,
    };

    /// The client program every fake service names (never started).
    const SERVICE_EXE: &str = r"C:\Program Files\Everything\Everything.exe";

    /// What the fake does and what it was asked.
    #[derive(Default)]
    struct Script {
        /// The client probes find, once the scripted ones are used up.
        live: Option<LiveIpc>,
        /// The next probes' answers, one each, before `live` stays.
        next: VecDeque<LiveIpc>,
        /// Why `launch` fails, when it does.
        launch: Option<LaunchError>,
        /// Whether a successful start brings a live client up, as the real one does.
        launch_answers: bool,
        /// Whether queries fail, as they do when Everything stops answering.
        query_fails: bool,
        /// What queries return (Everything's own matching and sorting are the fake's to skip:
        /// the post-pass decides what is listed either way).
        items: Vec<EverythingItem>,
        launched: Vec<EverythingVariant>,
        queries: Vec<QueryRequest>,
        probes: usize,
    }

    /// Everything as tests script it. Every method that changes the script is a builder; the
    /// recorded calls stay readable through `&self`, so keep an [`std::sync::Arc`] of it.
    pub(crate) struct FakeEverything {
        script: Mutex<Script>,
        /// The services every probe reports.
        services: Vec<ServiceInfo>,
    }

    impl FakeEverything {
        /// Everything installed as `variants`' services, with no client running.
        pub(crate) fn new(variants: &[EverythingVariant]) -> Self {
            Self {
                script: Mutex::new(Script {
                    launch_answers: true,
                    ..Script::default()
                }),
                services: variants
                    .iter()
                    .map(|variant| ServiceInfo {
                        variant: *variant,
                        exe: PathBuf::from(SERVICE_EXE),
                        running: false,
                    })
                    .collect(),
            }
        }

        /// A client of `variant` answers every probe (`db_loaded` false: still reading its
        /// volumes).
        #[must_use]
        pub(crate) fn live(mut self, variant: EverythingVariant, db_loaded: bool) -> Self {
            self.script.get_mut().live = Some(LiveIpc { variant, db_loaded });
            self
        }

        /// What the next probe finds (`db_loaded` false: a client still reading its volumes).
        /// Queued answers are used up one probe each, and the last one stays what probes find: a
        /// client that is loading when Arke looks first is queued twice, the second time loaded,
        /// so the poller takes it there.
        #[must_use]
        pub(crate) fn next_probe(mut self, variant: EverythingVariant, db_loaded: bool) -> Self {
            self.script
                .get_mut()
                .next
                .push_back(LiveIpc { variant, db_loaded });
            self
        }

        /// `launch` fails with `error`, as a missing program or a UAC prompt would.
        #[must_use]
        pub(crate) fn launch_fails(mut self, error: LaunchError) -> Self {
            self.script.get_mut().launch = Some(error);
            self
        }

        /// Queries fail, as they do when Everything stops answering.
        #[must_use]
        pub(crate) fn query_fails(mut self) -> Self {
            self.script.get_mut().query_fails = true;
            self
        }

        /// The items every query returns, in this order. A failing script ([`Self::query_fails`])
        /// still fails instead. Empty by default, like a database with nothing matching.
        #[must_use]
        pub(crate) fn answers(mut self, items: Vec<EverythingItem>) -> Self {
            self.script.get_mut().items = items;
            self
        }

        /// The variants `launch` was called for, in order.
        pub(crate) fn launched(&self) -> Vec<EverythingVariant> {
            self.script.lock().launched.clone()
        }

        /// The queries Everything was asked, in order.
        pub(crate) fn queries(&self) -> Vec<QueryRequest> {
            self.script.lock().queries.clone()
        }

        /// How many probes ran.
        pub(crate) fn probes(&self) -> usize {
            self.script.lock().probes
        }
    }

    impl Backend for FakeEverything {
        fn probe(&self) -> Probe {
            let mut script = self.script.lock();
            script.probes += 1;
            if let Some(live) = script.next.pop_front() {
                script.live = Some(live);
            }
            Probe {
                live: script.live,
                services: self.services.clone(),
            }
        }

        fn launch(&self, variant: EverythingVariant) -> Result<(), LaunchError> {
            let mut script = self.script.lock();
            script.launched.push(variant);
            if let Some(error) = script.launch {
                return Err(error);
            }
            if script.launch_answers {
                script.live = Some(LiveIpc {
                    variant,
                    db_loaded: true,
                });
                script.next.clear();
            }
            drop(script);
            Ok(())
        }

        fn query(&self, request: &QueryRequest) -> Result<Vec<EverythingItem>, QueryError> {
            let mut script = self.script.lock();
            script.queries.push(request.clone());
            if !script.query_fails {
                return Ok(script.items.clone());
            }
            // A client that stopped answering is gone: the next probe finds none, as after
            // Everything was closed.
            script.live = None;
            script.next.clear();
            drop(script);
            Err(QueryError::Timeout)
        }
    }
}
