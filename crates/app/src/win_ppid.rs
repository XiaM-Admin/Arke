//! Arke runs as UltraEdit's companion process: the copy that becomes the resident Arke, and the
//! windows that stay open without one, are created with `uedit32.exe` as their Windows parent
//! process, so UltraEdit's process-tree tooling treats Arke as one of UltraEdit's own processes.
//!
//! Windows lets a program name the parent of a process it starts, through
//! `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` on `CreateProcessW`: a documented mechanism for programs
//! that start a helper on another process's behalf (launchers, debuggers, and editors with the
//! helpers they run). Arke uses it for nothing else. It runs no code in UltraEdit, reads none of
//! its memory, inherits nothing from it (same token, desktop and working directory as any other
//! start), and touches its windows only for a copy Arke started itself and asked to run hidden.
//! The parent attribute names the process that appears as the parent, nothing more. As everywhere
//! else in Arke, when `uedit32.exe` can't be found, opened or started, this logs why and the copy
//! starts as usual, under the process that launched it.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, HWND, LPARAM, NTSTATUS, WAIT_TIMEOUT,
};
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    REG_ROUTINE_FLAGS, REG_SAM_FLAGS, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::System::Threading::{
    CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetCurrentProcess, GetProcessTimes, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS,
    PROCESS_BASIC_INFORMATION, PROCESS_CREATE_PROCESS, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, STARTF_USESHOWWINDOW, STARTUPINFOEXW,
    STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    SW_HIDE, ShowWindow,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

/// Marks the copy [`relaunch_under_uedit32`] starts, which only warns if its parent still isn't
/// `uedit32.exe`. It goes first, like `redirection_guard`'s marker: an argument left open at the
/// end of the command line (a drive root, `"C:\"`) would take in one added after it.
/// `parse_args` drops it.
pub(crate) const RELAUNCHED_ARG: &str = "--ppid-relaunched";

/// The helper that hides the windows of the UltraEdit copy Arke started: `--hide-uedit32-window
/// <pid>`. It exits before the log, settings or residency are opened (`main`).
pub(crate) const HIDE_WINDOW_ARG: &str = "--hide-uedit32-window";

/// The program Arke runs under.
const UEDIT32: &str = "uedit32.exe";

/// Names a `uedit32.exe` to use without looking for one.
const UEDIT32_VARIABLE: &str = "UEBRIDGE_UEDIT32";

/// How long the helper of [`run_window_hider_cli`] keeps looking for the windows of the UltraEdit
/// copy Arke started: 300 times, 10 ms apart. Windows UltraEdit opens after those three seconds
/// stay visible.
const HIDER_POLLS: usize = 300;
const HIDER_INTERVAL: Duration = Duration::from_millis(10);

/// What a starting Arke does about its Windows parent process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Start as usual: this copy already runs under UltraEdit, or it never becomes a long-lived
    /// process of its own (a COM activation, an elevated copy, a warm launch).
    Skip,
    /// Start again with UltraEdit as the parent, then exit.
    Relaunch,
}

/// [`Decision`], from whether this copy carries [`RELAUNCHED_ARG`] (`ppid_relaunched`), was
/// started by COM (`embedding`), already runs under UltraEdit (`has_uedit32_parent`), stays
/// elevated and so never becomes resident (`elevated`, `elevation::Plan::Standalone`, #451) and
/// whether a resident Arke already answers (`resident_exists`). The first matching row wins:
///
/// | Condition | Action |
/// |---|---|
/// | `embedding` | [`Decision::Skip`] (COM waits for this process to register its class) |
/// | `ppid_relaunched` or `has_uedit32_parent` | [`Decision::Skip`] (already done) |
/// | `elevated` | [`Decision::Skip`] (never becomes resident) |
/// | `resident_exists` | [`Decision::Skip`] (warm: hand off or exit; `main` still starts again if
///   residency is taken anyway because the resident went away in between) |
/// | any other start | [`Decision::Relaunch`] |
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "five yes/no facts; a struct of five bools trips the struct lint instead"
)]
pub(crate) const fn decide_reparent(
    ppid_relaunched: bool,
    embedding: bool,
    has_uedit32_parent: bool,
    elevated: bool,
    resident_exists: bool,
) -> Decision {
    if embedding || ppid_relaunched || has_uedit32_parent || elevated || resident_exists {
        Decision::Skip
    } else {
        Decision::Relaunch
    }
}

/// Whether this copy was started by [`relaunch_under_uedit32`]: it carries [`RELAUNCHED_ARG`]
/// among the leading internal flags (`redirection_guard::leading_internal_flag`).
pub(crate) fn relaunched() -> bool {
    crate::redirection_guard::leading_internal_flag(std::env::args_os().skip(1), RELAUNCHED_ARG)
}

/// The command line for the copy [`relaunch_under_uedit32`] starts: the program name as `exe`
/// (quoted), then [`RELAUNCHED_ARG`], then this copy's arguments exactly as they came, NUL
/// terminated as `CreateProcessW` wants it. `raw` is this process's whole command line
/// (`GetCommandLineW`), program name included.
///
/// The marker goes first for the same reason `redirection_guard`'s does: an argument left open at
/// the end of the command line (a drive root, `"C:\"`) would take in one put after it. Arguments
/// that aren't valid Unicode, lone surrogates included, are copied unit for unit.
fn build_relaunch_command_line(exe: &OsStr, raw: &[u16]) -> Vec<u16> {
    let mut line: Vec<u16> = Vec::with_capacity(exe.len() + RELAUNCHED_ARG.len() + 4);
    line.push(u16::from(b'"'));
    line.extend(exe.encode_wide());
    line.push(u16::from(b'"'));
    line.push(u16::from(b' '));
    line.extend(RELAUNCHED_ARG.encode_utf16());
    let tail = crate::redirection_guard::arguments(raw);
    if !tail.is_empty() {
        line.push(u16::from(b' '));
        line.extend_from_slice(tail);
    }
    line.push(0);
    line
}

/// The program path in a registry `DisplayIcon` value: `"C:\...\uedit32.exe",0`,
/// `C:\...\uedit32.exe,-1` or a plain path. The quotes and the icon index go; everything else is
/// left as it is, environment variables included (a path that doesn't exist then fails
/// validation, and the next candidate is tried).
fn parse_display_icon(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    // The quotes may wrap the path alone (`"path",0`) or the whole value (`"path,0"`).
    let value = value.strip_prefix('"').map_or(value, |quoted| {
        quoted.split_once('"').map_or(quoted, |(path, _)| path)
    });
    let path = match value.rsplit_once(',') {
        Some((path, index)) if index.trim().parse::<i32>().is_ok() => path,
        _ => value,
    };
    let path = path.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// The `uedit32.exe` a registry `InstallLocation` names: the folder may come quoted, and with a
/// trailing separator.
fn install_location_candidate(location: &str) -> Option<PathBuf> {
    let location = location.trim().trim_matches('"').trim();
    if location.is_empty() {
        return None;
    }
    Some(PathBuf::from(location).join(UEDIT32))
}

/// Whether `path`'s file name is `uedit32.exe`, whatever the case (Windows compares names without
/// case).
fn has_uedit32_basename(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(UEDIT32))
}

/// Whether `path` is an existing `uedit32.exe`.
fn is_uedit32_file(path: &Path) -> bool {
    has_uedit32_basename(path) && path.is_file()
}

/// The process id in `--hide-uedit32-window <pid>`, when `arg` is one.
pub(crate) fn parse_pid_arg(arg: &str) -> Option<u32> {
    arg.trim().parse().ok().filter(|&pid| pid != 0)
}

// ─── The running parent, and the one to run under

/// A process handle, closed on drop.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed once, here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A `uedit32.exe` that can be named as the parent of the copy [`relaunch_under_uedit32`] starts.
struct Parent {
    process: Handle,
    pid: u32,
    source: Source,
}

/// Where the `uedit32.exe` used as the parent came from, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// A copy that was already running.
    Running,
    /// [`UEDIT32_VARIABLE`].
    Environment,
    /// Next to `arke.exe`.
    Sibling,
    /// An `Uninstall` entry or `App Paths` in the registry.
    Registry,
    /// The `IDM Computer Solutions\UltraEdit` folder under `%ProgramFiles%`.
    ProgramFiles,
    /// Started by this copy, hidden, and left running for the next one.
    Started,
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Running => "already running",
            Self::Environment => UEDIT32_VARIABLE,
            Self::Sibling => "next to arke.exe",
            Self::Registry => "from the registry",
            Self::ProgramFiles => "in %ProgramFiles%",
            Self::Started => "started for this copy",
        })
    }
}

/// The id of this process's parent (0 when the parent has exited: Windows keeps no record then).
fn parent_pid() -> Option<u32> {
    // SAFETY: GetCurrentProcess returns a pseudo handle that needs no closing and has query
    // access to this process.
    parent_pid_of(unsafe { GetCurrentProcess() })
}

/// The id of the process that started `process`.
fn parent_pid_of(process: HANDLE) -> Option<u32> {
    let mut info = PROCESS_BASIC_INFORMATION {
        ExitStatus: NTSTATUS(0),
        PebBaseAddress: std::ptr::null_mut(),
        AffinityMask: 0,
        BasePriority: 0,
        UniqueProcessId: 0,
        InheritedFromUniqueProcessId: 0,
    };
    // SAFETY: `info` is writable for its size; the handle has query access.
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            ProcessBasicInformation,
            (&raw mut info).cast(),
            u32::try_from(size_of::<PROCESS_BASIC_INFORMATION>()).ok()?,
            std::ptr::null_mut(),
        )
    };
    if status.0 < 0 {
        return None;
    }
    u32::try_from(info.InheritedFromUniqueProcessId).ok()
}

/// Whether this copy already runs under `uedit32.exe`: its parent's program is that one, and the
/// parent is older than this process (a reused id belongs to a younger process, not to the one
/// that started this copy).
pub(crate) fn has_uedit32_parent() -> bool {
    let Some(parent) = parent_pid() else {
        return false;
    };
    if parent == 0 {
        return false;
    }
    let named = crate::instance::process_exe(parent).is_some_and(|exe| has_uedit32_basename(&exe));
    named && started_before_us(parent)
}

/// Whether process `pid` was created no later than this process, as the process that started this
/// copy must have been.
fn started_before_us(pid: u32) -> bool {
    match (creation_time(pid), creation_time(std::process::id())) {
        (Some(parent), Some(me)) => parent <= me,
        _ => false,
    }
}

/// When process `pid` was created: 100 ns units since 1601, as `GetProcessTimes` reports it.
fn creation_time(pid: u32) -> Option<u64> {
    // SAFETY: plain Win32 call; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut created = FILETIME::default();
    // All four are passed because `GetProcessTimes` writes every one: null for the unused three
    // is an access violation inside KernelBase, not a quiet no-op.
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: all four out pointers are valid for the call; the handle has query access.
    let read = unsafe {
        GetProcessTimes(
            process,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    // SAFETY: closes the handle opened above.
    let _ = unsafe { CloseHandle(process) };
    read.ok()?;
    Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// A `uedit32.exe` that is already running and accepts being named as the parent: the process ids
/// are tried in ascending order, since an elevated UltraEdit refuses the open while a later
/// standard one may accept it.
fn find_existing_uedit32_parent() -> Option<Parent> {
    let mut pids = vec![0u32; 4096];
    let mut read = 0u32;
    let bytes = u32::try_from(pids.len() * size_of::<u32>()).ok()?;
    // SAFETY: `pids` is writable for `bytes` bytes; `read` is a valid out pointer.
    if unsafe { EnumProcesses(pids.as_mut_ptr(), bytes, &raw mut read) }.is_err() {
        return None;
    }
    pids.truncate(read as usize / size_of::<u32>());
    let me = std::process::id();
    pids.retain(|&pid| pid != 0 && pid != me);
    pids.sort_unstable();
    for pid in pids {
        let named = crate::instance::process_exe(pid).is_some_and(|exe| has_uedit32_basename(&exe));
        if !named {
            continue;
        }
        // SAFETY: plain Win32 call; the handle is closed on drop.
        if let Ok(process) = unsafe { OpenProcess(PROCESS_CREATE_PROCESS, false, pid) } {
            return Some(Parent {
                process: Handle(process),
                pid,
                source: Source::Running,
            });
        }
    }
    None
}

/// A `uedit32.exe` to start: the environment variable first (a test or a portable setup names
/// it), then the folder `arke.exe` is in, then the registry, then the default install folders.
fn uedit32_candidates() -> Vec<(PathBuf, Source)> {
    let mut out = Vec::new();
    if let Some(value) = std::env::var_os(UEDIT32_VARIABLE) {
        let path = unquoted(&value);
        out.push((
            std::path::absolute(&path).unwrap_or(path),
            Source::Environment,
        ));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        out.push((dir.join(UEDIT32), Source::Sibling));
    }
    out.extend(registry_candidates());
    for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(variable) {
            out.push((
                PathBuf::from(dir)
                    .join("IDM Computer Solutions")
                    .join("UltraEdit")
                    .join(UEDIT32),
                Source::ProgramFiles,
            ));
        }
    }
    out
}

/// The first candidate that is an existing `uedit32.exe`, with where it was found. A path seen
/// before (Windows paths compare without case) is looked at once.
fn resolve_uedit32_path() -> Option<(PathBuf, Source)> {
    let mut seen: Vec<String> = Vec::new();
    for (path, source) in uedit32_candidates() {
        let key = path.as_os_str().to_string_lossy().to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if is_uedit32_file(&path) {
            return Some((path, source));
        }
    }
    None
}

/// `path` without quotes a shell or a settings box may have left around it, and without the
/// blanks around that.
fn unquoted(path: &OsStr) -> PathBuf {
    match path.to_str() {
        Some(text) => PathBuf::from(text.trim().trim_matches('"').trim()),
        None => PathBuf::from(path),
    }
}

/// Which registry view to read: a 64-bit Windows keeps a 32-bit and a 64-bit copy of the keys, and
/// either may hold the installed UltraEdit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Bit64,
    Bit32,
}

impl View {
    /// The flag that makes `RegOpenKeyExW` open this view.
    const fn sam(self) -> REG_SAM_FLAGS {
        match self {
            Self::Bit64 => KEY_WOW64_64KEY,
            Self::Bit32 => KEY_WOW64_32KEY,
        }
    }

    /// The flag that makes `RegGetValueW` read this view.
    const fn routine(self) -> REG_ROUTINE_FLAGS {
        match self {
            Self::Bit64 => RRF_SUBKEY_WOW6464KEY,
            Self::Bit32 => RRF_SUBKEY_WOW6432KEY,
        }
    }
}

/// `uedit32.exe` as the registry names it: in every `Uninstall` entry whose `DisplayName` is
/// UltraEdit's, and in the `App Paths` entry for the program, in both roots and both views.
fn registry_candidates() -> Vec<(PathBuf, Source)> {
    let mut out = Vec::new();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for view in [View::Bit64, View::Bit32] {
            out.extend(uninstall_candidates(root, view));
            if let Some(path) = app_path(root, view) {
                out.push((path, Source::Registry));
            }
        }
    }
    out
}

/// The `InstallLocation` and `DisplayIcon` of the `Uninstall` entries that name UltraEdit.
fn uninstall_candidates(root: HKEY, view: View) -> Vec<(PathBuf, Source)> {
    /// Where installed programs are listed, program by program.
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    /// Every name Windows ships in the key fits: 255 characters at most.
    const NAME: usize = 256;
    let mut key = HKEY::default();
    let subkey = wide(OsStr::new(UNINSTALL));
    // SAFETY: `subkey` is NUL-terminated; the handle is closed below.
    let opened = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_READ | view.sam(),
            &raw mut key,
        )
    };
    if opened.is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut name = [0u16; NAME];
    for index in 0.. {
        let mut len = u32::try_from(NAME).unwrap_or(0);
        // SAFETY: `name` holds `len` UTF-16 units for the call to write; the class and last-write
        // times are not needed (null is allowed for them).
        let listed = unsafe {
            RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &raw mut len,
                None,
                None,
                None,
                None,
            )
        };
        if listed.is_err() {
            break;
        }
        let entry = String::from_utf16_lossy(&name[..len as usize]);
        let entry = format!(r"{UNINSTALL}\{entry}");
        let Some(display) = read_value(root, &entry, "DisplayName", view) else {
            continue;
        };
        if !display.to_lowercase().contains("ultraedit") {
            continue;
        }
        if let Some(path) = read_value(root, &entry, "InstallLocation", view)
            .and_then(|value| install_location_candidate(&value))
        {
            out.push((path, Source::Registry));
        }
        if let Some(path) = read_value(root, &entry, "DisplayIcon", view)
            .and_then(|value| parse_display_icon(&value))
        {
            out.push((path, Source::Registry));
        }
    }
    // SAFETY: opened above.
    let _ = unsafe { RegCloseKey(key) };
    out
}

/// The default value of `App Paths\uedit32.exe`: the program's path, as Windows writes it there
/// when the program registers itself.
fn app_path(root: HKEY, view: View) -> Option<PathBuf> {
    /// Where Windows keeps the path of a program other programs may start.
    const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\uedit32.exe";
    read_value(root, APP_PATHS, "", view).map(|value| unquoted(OsStr::new(&value)))
}

/// A string value of a registry key, read in `view`, without expanding environment variables
/// (`%ProgramFiles%` stays as it is: such a path doesn't exist, so validation moves on).
fn read_value(root: HKEY, key: &str, value: &str, view: View) -> Option<String> {
    let (key, value) = (wide(OsStr::new(key)), wide(OsStr::new(value)));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND | view.routine();
    let mut bytes = 0u32;
    // SAFETY: both names are NUL-terminated; this call only reads the size.
    let sized = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            flags,
            None,
            None,
            Some(&raw mut bytes),
        )
    };
    if sized.is_err() || bytes < 2 {
        return None;
    }
    let mut buf = vec![0u16; bytes as usize / 2 + 1];
    // SAFETY: `buf` holds at least `bytes` bytes; both names are NUL-terminated.
    let read = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    if read.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

// ─── Starting UltraEdit, and the helper that hides its windows

/// Starts `exe` hidden, in its own folder, and returns it as the parent to use. `None` when it
/// can't be started or exits at once: UltraEdit is single-instance, so a second start can forward
/// to the copy already running and exit, and a dead id used as the parent would leave the process
/// tree silently wrong.
fn spawn_hidden_uedit32(exe: &Path) -> Option<Parent> {
    let application = wide(exe.as_os_str());
    let mut command_line = quoted_command_line(exe.as_os_str());
    let directory = exe
        .parent()
        .map_or_else(Vec::new, |dir| wide(dir.as_os_str()));
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>()).ok()?,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_HIDE.0 as u16,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: `application` and `command_line` are NUL-terminated, `startup` is filled in as the
    // API requires, `directory` is NUL-terminated (or null without one), and `info` is a valid out
    // pointer.
    let created = unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            if directory.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(directory.as_ptr())
            },
            &raw const startup,
            &raw mut info,
        )
    };
    if created.is_err() {
        return None;
    }
    // SAFETY: the thread handle came from the call above and is closed once, here.
    let _ = unsafe { CloseHandle(info.hThread) };
    // Whether the copy is still there, asked of the handle `CreateProcessW` returns: it has every
    // access right, `PROCESS_SYNCHRONIZE` included. The handle the parent attribute needs below
    // has only `PROCESS_CREATE_PROCESS`, and `WaitForSingleObject` fails on a handle without
    // `PROCESS_SYNCHRONIZE`, which would read as "exited" for a copy that is running.
    // SAFETY: the handle has synchronize access; a zero timeout only asks whether it has exited
    // already.
    let running = unsafe { WaitForSingleObject(info.hProcess, 0) == WAIT_TIMEOUT };
    // SAFETY: closes the process handle `CreateProcessW` returned, once, here.
    let _ = unsafe { CloseHandle(info.hProcess) };
    if !running {
        return None;
    }
    // SAFETY: plain Win32 call; the handle is closed on drop.
    let process = unsafe { OpenProcess(PROCESS_CREATE_PROCESS, false, info.dwProcessId) }.ok()?;
    Some(Parent {
        process: Handle(process),
        pid: info.dwProcessId,
        source: Source::Started,
    })
}

/// `exe` as its own quoted, NUL-terminated command line: the program name a program that reads
/// its arguments (`argv[0]`) expects, with no arguments.
fn quoted_command_line(exe: &OsStr) -> Vec<u16> {
    let mut line: Vec<u16> = Vec::with_capacity(exe.len() + 3);
    line.push(u16::from(b'"'));
    line.extend(exe.encode_wide());
    line.push(u16::from(b'"'));
    line.push(0);
    line
}

/// Starts the helper that hides the windows the UltraEdit copy Arke started shows a moment later,
/// without waiting for it: `arke.exe --hide-uedit32-window <pid>`, no console of its own.
fn spawn_window_hider(pid: u32) {
    use std::os::windows::process::CommandExt as _;
    /// The helper opens no console window of its own.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let hider = std::process::Command::new(exe)
        .arg(HIDE_WINDOW_ARG)
        .arg(pid.to_string())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(err) = hider {
        log::warn!("cannot start the helper that hides UltraEdit's window: {err}");
    }
}

/// `arke.exe --hide-uedit32-window <pid>`: hides the top-level windows of the UltraEdit copy this
/// Arke started, looking for up to three seconds, then exits. Run in a helper process
/// ([`spawn_window_hider`]): it opens no log file, settings or resident pipe, and no window.
pub(crate) fn run_window_hider_cli(pid: u32) {
    for _ in 0..HIDER_POLLS {
        if !process_alive(pid) {
            return;
        }
        hide_windows_of(pid);
        std::thread::sleep(HIDER_INTERVAL);
    }
}

/// Whether process `pid` is still running. Without access to it, it is taken to be: the helper
/// only has to stop looking early.
fn process_alive(pid: u32) -> bool {
    // SAFETY: plain Win32 call; the handle is closed below.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return true;
    };
    // SAFETY: the handle has synchronize access; a zero timeout only asks whether it has exited.
    let alive = unsafe { WaitForSingleObject(process, 0) == WAIT_TIMEOUT };
    // SAFETY: closes the handle opened above.
    let _ = unsafe { CloseHandle(process) };
    alive
}

/// Hides every visible top-level window of process `pid`.
fn hide_windows_of(pid: u32) {
    // SAFETY: the callback only reads the `u32` passed here, which lives until `EnumWindows`
    // returns.
    let _ = unsafe { EnumWindows(Some(hide_window), LPARAM((&raw const pid) as isize)) };
}

/// The [`EnumWindows`] callback of [`hide_windows_of`]: hides `hwnd` when it is a visible
/// top-level window of the process `lparam` names, and keeps enumerating.
unsafe extern "system" fn hide_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the `u32` [`hide_windows_of`] passes, valid until `EnumWindows` returns.
    let pid = unsafe { *(lparam.0 as *const u32) };
    let mut window_pid = 0u32;
    // SAFETY: `hwnd` comes from `EnumWindows`; `window_pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut window_pid)) };
    // SAFETY: `hwnd` comes from `EnumWindows`.
    if window_pid == pid && unsafe { IsWindowVisible(hwnd) }.as_bool() {
        // SAFETY: `hwnd` comes from `EnumWindows`, and this only makes a window of the UltraEdit
        // copy Arke started invisible; nothing is read from or written to its memory.
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
    BOOL(1)
}

// ─── Starting this copy again under UltraEdit

/// Starts `application` with `command_line` and `parent` as its Windows parent
/// (`PROC_THREAD_ATTRIBUTE_PARENT_PROCESS`), without inheriting handles, and returns the new
/// process's id. Its handles are closed here: nothing else needs them.
fn spawn_as_child_of(
    parent: HANDLE,
    application: &[u16],
    command_line: &mut [u16],
    directory: PCWSTR,
) -> Result<u32, String> {
    let mut size = 0usize;
    // SAFETY: this call only asks how much memory the list needs and writes it to `size`; without
    // a list pointer it fails with ERROR_INSUFFICIENT_BUFFER, as documented.
    let sized = unsafe { InitializeProcThreadAttributeList(None, 1, None, &raw mut size) };
    if sized.is_ok() || size == 0 {
        return Err("no size for the parent attribute list".into());
    }
    // The list must be pointer aligned; a `Vec<u64>` is, a `Vec<u8>` isn't guaranteed to be.
    let mut buffer = vec![0u64; size.div_ceil(size_of::<u64>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    // SAFETY: `list` points to `size` bytes in `buffer`, which outlives it; the attribute count
    // matches the one attribute added below.
    let initialized =
        unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &raw mut size) };
    if let Err(err) = initialized {
        return Err(format!(
            "cannot initialize the parent attribute list ({err})"
        ));
    }
    let list = ParentAttributes(list);
    // SAFETY: `list` was initialized above, and the value points to `parent` for the size the
    // attribute documents.
    let updated = unsafe {
        UpdateProcThreadAttribute(
            list.0,
            0,
            PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize,
            Some((&raw const parent).cast()),
            size_of::<HANDLE>(),
            None,
            None,
        )
    };
    if let Err(err) = updated {
        return Err(format!("cannot name the parent process ({err})"));
    }
    let siex = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: u32::try_from(size_of::<STARTUPINFOEXW>()).map_err(|err| err.to_string())?,
            ..Default::default()
        },
        lpAttributeList: list.0,
    };
    let mut info = PROCESS_INFORMATION::default();
    // DETACHED_PROCESS: a debug build is a console program, and a new console under a GUI desktop
    // program (UltraEdit) is one the copy never gets: its DLL initialization fails (0xC0000142).
    // Detached, it gets no console to need; a release build (GUI subsystem) ignores the flag.
    // SAFETY: `application` and `command_line` are NUL-terminated, `siex` carries the initialized
    // list with `cb` at its size, `directory` is NUL-terminated or null, and `info` is a valid out
    // pointer.
    let created = unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS,
            None,
            directory,
            &raw const siex.StartupInfo,
            &raw mut info,
        )
    };
    // The list is only read while the process is created, and `buffer` outlives it.
    drop(list);
    created.map_err(|err| format!("cannot start the copy under the parent process ({err})"))?;
    // SAFETY: both handles came from the call above and are closed once, here.
    unsafe {
        let _ = CloseHandle(info.hThread);
        let _ = CloseHandle(info.hProcess);
    }
    Ok(info.dwProcessId)
}

/// An initialized `PROC_THREAD_ATTRIBUTE_LIST`, deleted on drop so that an early return never
/// leaks it.
struct ParentAttributes(LPPROC_THREAD_ATTRIBUTE_LIST);

impl Drop for ParentAttributes {
    fn drop(&mut self) {
        // SAFETY: the list was initialized by `InitializeProcThreadAttributeList` and is deleted
        // once, here.
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

/// Starts this copy again with `parent` as its Windows parent, with this copy's arguments and
/// working folder. Returns the new process's id.
fn create_process_with_parent(parent: &Parent) -> Result<u32, String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let application = wide(exe.as_os_str());
    let mut command_line = build_relaunch_command_line(exe.as_os_str(), &raw_command_line());
    let directory =
        std::env::current_dir().map_or_else(|_| Vec::new(), |dir| wide(dir.as_os_str()));
    // The new copy is started by this process: let it take the foreground this one may have.
    // SAFETY: no pointers; at worst it fails, which only means its window may open behind.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    spawn_as_child_of(
        parent.process.0,
        &application,
        &mut command_line,
        if directory.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(directory.as_ptr())
        },
    )
}

/// This process's whole command line, program name included, as Windows wrote it.
fn raw_command_line() -> Vec<u16> {
    // SAFETY: no arguments; the string is valid for the life of this process.
    let command_line = unsafe { windows::Win32::System::Environment::GetCommandLineW() };
    // SAFETY: `command_line` is a valid NUL-terminated string (above), copied right away.
    unsafe { command_line.as_wide() }.to_vec()
}

/// The `uedit32.exe` to name as the parent: one already running, or one started here, hidden, for
/// this copy (and left running for the next one).
fn uedit32_parent() -> Option<Parent> {
    if let Some(parent) = find_existing_uedit32_parent() {
        return Some(parent);
    }
    let Some((exe, source)) = resolve_uedit32_path() else {
        log::warn!(
            "uedit32.exe is not running and was not found (in {UEDIT32_VARIABLE}, next to \
             arke.exe, in the registry or in %ProgramFiles%): running without it as this copy's \
             parent"
        );
        return None;
    };
    let Some(parent) = spawn_hidden_uedit32(&exe) else {
        log::warn!(
            "the uedit32.exe {} ({source}) could not be started, or exited at once: running \
             without it as this copy's parent",
            exe.display()
        );
        return None;
    };
    log::info!(
        "started uedit32.exe {} hidden ({source}); its window is hidden by a helper",
        exe.display()
    );
    spawn_window_hider(parent.pid);
    Some(parent)
}

/// Starts this copy again under `uedit32.exe` when it can, and returns whether it did: `true`
/// means the new copy is starting and this one has to exit.
///
/// Nothing is started (`false`) for the copy this started itself: it was given the parent it has,
/// and starting again would loop. When `uedit32.exe` can't be found, opened or started, or the
/// new copy can't be created under it, this says why in the log and returns `false`, so Arke
/// starts as usual.
pub(crate) fn relaunch_under_uedit32() -> bool {
    if relaunched() {
        // This copy is the result: it runs under UltraEdit unless something (a policy, a dead
        // UltraEdit) kept the parent, which is the one case worth a warning.
        if !has_uedit32_parent() {
            log::warn!(
                "started again to run under uedit32.exe, but this copy's parent is not it: \
                 running as usual"
            );
        }
        return false;
    }
    if has_uedit32_parent() {
        log::debug!("already running under uedit32.exe");
        return false;
    }
    let Some(parent) = uedit32_parent() else {
        return false;
    };
    match create_process_with_parent(&parent) {
        Ok(pid) => {
            log::info!(
                "started Arke again (pid {pid}) under uedit32.exe (pid {}, {}): this copy exits",
                parent.pid,
                parent.source
            );
            true
        }
        Err(err) => {
            log::warn!(
                "starting Arke again under uedit32.exe (pid {}) failed ({err}): running as usual",
                parent.pid
            );
            false
        }
    }
}

/// `text` as a NUL-terminated UTF-16 string, as the Win32 wide APIs want it.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_stays_runs_under_ultraedit() {
        // One loop per yes/no fact: only the all-no case starts again.
        for flags in 0..(1u8 << 5) {
            let decision = decide_reparent(
                flags & 1 != 0,
                flags & 2 != 0,
                flags & 4 != 0,
                flags & 8 != 0,
                flags & 16 != 0,
            );
            let expected = if flags == 0 {
                Decision::Relaunch
            } else {
                Decision::Skip
            };
            assert_eq!(decision, expected, "flags {flags:05b}");
        }
        // The rows the caller relies on, one at a time.
        assert_eq!(
            decide_reparent(false, true, false, false, false),
            Decision::Skip,
            "a COM activation waits for this process"
        );
        assert_eq!(
            decide_reparent(true, false, false, false, false),
            Decision::Skip,
            "the copy this started never starts again"
        );
        assert_eq!(
            decide_reparent(false, false, true, false, false),
            Decision::Skip,
            "already UltraEdit's child"
        );
        assert_eq!(
            decide_reparent(false, false, false, true, false),
            Decision::Skip,
            "an elevated copy never becomes resident"
        );
        assert_eq!(
            decide_reparent(false, false, false, false, true),
            Decision::Skip,
            "a warm launch hands off to the resident Arke"
        );
        // Cold, standard and alone: the resident, a standalone window or `--no-resident`.
        assert_eq!(
            decide_reparent(false, false, false, false, false),
            Decision::Relaunch
        );
    }

    /// [`build_relaunch_command_line`] for a text command line.
    fn command_line(exe: &str, raw: &str) -> Vec<u16> {
        build_relaunch_command_line(OsStr::new(exe), &raw.encode_utf16().collect::<Vec<u16>>())
    }

    /// [`command_line`] as text, without the closing NUL.
    fn command_line_text(exe: &str, raw: &str) -> String {
        let line = command_line(exe, raw);
        assert_eq!(line.last(), Some(&0), "NUL terminated for CreateProcessW");
        String::from_utf16_lossy(&line[..line.len() - 1])
    }

    #[test]
    fn the_relaunch_line_keeps_the_arguments_and_puts_the_marker_first() {
        assert_eq!(
            command_line_text(
                r"C:\Program Files\Arke\arke.exe",
                r#""C:\Program Files\Arke\arke.exe" --background"#
            ),
            r#""C:\Program Files\Arke\arke.exe" --ppid-relaunched --background"#
        );
        assert_eq!(
            command_line_text("C:\\Arke\\arke.exe", "arke.exe"),
            "\"C:\\Arke\\arke.exe\" --ppid-relaunched"
        );
        assert_eq!(
            command_line_text("C:\\Arke\\arke.exe", ""),
            "\"C:\\Arke\\arke.exe\" --ppid-relaunched"
        );
        // A drive root as the shell passes it stays exactly as it came.
        assert_eq!(
            command_line_text("C:\\Arke\\arke.exe", r#""C:\Arke\arke.exe" "C:\""#),
            "\"C:\\Arke\\arke.exe\" --ppid-relaunched \"C:\\\""
        );
        // Arguments that aren't valid Unicode keep their units, lone surrogate included.
        let raw: Vec<u16> = "arke.exe C:\\a"
            .encode_utf16()
            .chain([0xD800])
            .chain(" --new-window".encode_utf16())
            .collect();
        let line = build_relaunch_command_line(OsStr::new(r"C:\Arke\arke.exe"), &raw);
        let start = r#""C:\Arke\arke.exe" --ppid-relaunched C:\a"#.encode_utf16().count();
        assert_eq!(line[start], 0xD800);
        assert_eq!(
            String::from_utf16_lossy(&line[start + 1..line.len() - 1]),
            " --new-window"
        );
    }

    #[test]
    fn a_display_icon_gives_the_program_path() {
        assert_eq!(
            parse_display_icon(
                r#""C:\Program Files\IDM Computer Solutions\UltraEdit\uedit32.exe",0"#
            ),
            Some(PathBuf::from(
                r"C:\Program Files\IDM Computer Solutions\UltraEdit\uedit32.exe"
            ))
        );
        assert_eq!(
            parse_display_icon(r"C:\UE\uedit32.exe,-1"),
            Some(PathBuf::from(r"C:\UE\uedit32.exe"))
        );
        assert_eq!(
            parse_display_icon(r"C:\UE\uedit32.exe, 0"),
            Some(PathBuf::from(r"C:\UE\uedit32.exe"))
        );
        assert_eq!(
            parse_display_icon(r"C:\UE\uedit32.exe"),
            Some(PathBuf::from(r"C:\UE\uedit32.exe"))
        );
        // A comma that is part of the path stays: only a trailing index is one.
        assert_eq!(
            parse_display_icon(r"C:\UE, Inc\uedit32.exe"),
            Some(PathBuf::from(r"C:\UE, Inc\uedit32.exe"))
        );
        assert_eq!(
            parse_display_icon(r#""C:\UE\uedit32.exe""#),
            Some(PathBuf::from(r"C:\UE\uedit32.exe"))
        );
        assert_eq!(parse_display_icon(""), None);
        assert_eq!(parse_display_icon("   "), None);
        assert_eq!(parse_display_icon(r#"",0"#), None);
    }

    #[test]
    fn an_install_location_is_a_folder_for_the_program() {
        assert_eq!(
            install_location_candidate(r"C:\Program Files\IDM Computer Solutions\UltraEdit"),
            Some(PathBuf::from(
                r"C:\Program Files\IDM Computer Solutions\UltraEdit\uedit32.exe"
            ))
        );
        assert_eq!(
            install_location_candidate(r#""C:\UE\""#),
            Some(PathBuf::from(r"C:\UE\uedit32.exe"))
        );
        assert_eq!(
            install_location_candidate("  C:\\UE\\  "),
            Some(PathBuf::from(r"C:\UE\uedit32.exe"))
        );
        assert_eq!(install_location_candidate(""), None);
        assert_eq!(install_location_candidate(r#""""#), None);
    }

    #[test]
    fn only_uedit32_exe_is_uedit32_exe() {
        assert!(has_uedit32_basename(Path::new(r"C:\UE\uedit32.exe")));
        assert!(has_uedit32_basename(Path::new(r"C:\UE\UEDIT32.EXE")));
        assert!(has_uedit32_basename(Path::new(r"uedit32.exe")));
        assert!(!has_uedit32_basename(Path::new(r"C:\UE\uedit32.exe.bak")));
        assert!(!has_uedit32_basename(Path::new(r"C:\UE\uedit64.exe")));
        assert!(!has_uedit32_basename(Path::new(r"C:\UE")));
        assert!(!has_uedit32_basename(Path::new(r"C:\UE\")));
    }

    #[test]
    fn a_candidate_must_be_an_existing_file_named_uedit32_exe() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let exe = dir.path().join("uedit32.exe");
        std::fs::write(&exe, b"").expect("a file");
        assert!(is_uedit32_file(&exe));
        assert!(!is_uedit32_file(&dir.path().join("uedit64.exe")));
        assert!(!is_uedit32_file(&dir.path().join("missing.exe")));
        assert!(!is_uedit32_file(dir.path()), "a folder is not the program");
    }

    #[test]
    fn the_window_hider_wants_a_process_id() {
        assert_eq!(parse_pid_arg("1234"), Some(1234));
        assert_eq!(parse_pid_arg(" 1234 "), Some(1234));
        assert_eq!(parse_pid_arg("0"), None);
        assert_eq!(parse_pid_arg("-1"), None);
        assert_eq!(parse_pid_arg("arke"), None);
        assert_eq!(parse_pid_arg(""), None);
    }

    /// The mechanism itself: a process started with the parent attribute names the process whose
    /// handle it was given as its parent. Skips (without failing) when no second program can be
    /// started here, as on a locked-down machine.
    #[test]
    fn the_parent_attribute_names_the_process_that_was_chosen() {
        use std::os::windows::ffi::OsStrExt as _;
        use std::process::{Command, Stdio};
        use windows::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
        let system = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let ping = system.join("System32").join("ping.exe");
        if !ping.is_file() {
            return;
        }
        let quiet = |command: &mut Command| {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        };
        let Ok(mut parent) = quiet(Command::new(&ping).args(["-n", "10", "127.0.0.1"])) else {
            return;
        };
        // The attribute needs a handle with PROCESS_CREATE_PROCESS; a policy may refuse it, and
        // then there is nothing to check here.
        // SAFETY: plain Win32 call; the handle is closed below.
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_CREATE_PROCESS, false, parent.id()) })
        else {
            let _ = parent.kill();
            return;
        };
        let application = wide(ping.as_os_str());
        let mut line: Vec<u16> = Vec::new();
        line.push(u16::from(b'"'));
        line.extend(ping.as_os_str().encode_wide());
        line.push(u16::from(b'"'));
        line.extend(" -n 10 127.0.0.1".encode_utf16());
        line.push(0);
        let spawned = spawn_as_child_of(handle, &application, &mut line, PCWSTR::null());
        // SAFETY: closes the handle opened above.
        let _ = unsafe { CloseHandle(handle) };
        let Ok(pid) = spawned else {
            let _ = parent.kill();
            return;
        };
        // SAFETY: plain Win32 call; the handle is closed below.
        let found = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .ok()
            .and_then(|child| {
                let parent_of_child = parent_pid_of(child);
                // SAFETY: closes the handle opened above.
                let _ = unsafe { CloseHandle(child) };
                parent_of_child
            });
        // SAFETY: plain Win32 call; the handle is closed below.
        if let Ok(child) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
            // SAFETY: the handle has terminate access.
            let _ = unsafe { TerminateProcess(child, 0) };
            // SAFETY: closes the handle opened above.
            let _ = unsafe { CloseHandle(child) };
        }
        let chosen = parent.id();
        let _ = parent.kill();
        assert_eq!(
            found,
            Some(chosen),
            "the copy's parent is the process named by the attribute"
        );
    }
}
