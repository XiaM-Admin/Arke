# Technical Design: Spoof arke.exe PPID to uedit32.exe

## 1. Architecture Overview

Add a Windows-only module `crates/app/src/win_ppid.rs` (gated or compiled for `cfg(windows)`, consistent with `win_takeover.rs` and `redirection_guard.rs` in the Windows-only `arke-app` crate) and integrate it at two points in `crates/app/src/main.rs`:

1. **Early helper exit in `main()`** (before `app_main`, alongside `--pick-file` / `--com-check`):
   - Handle `--hide-uedit32-window <pid>` so an auto-started `uedit32.exe` can have its startup flash windows hidden asynchronously without delaying `arke.exe` startup or holding `arke.log` open.
2. **Self-reparent gate in `app_main()`**:
   - After `crashlog::init()`, `redirection_guard::restart_unguarded()`, and `elevation::start_unelevated()`.
   - Before residency negotiation (`instance::listen()` / `hand_off()`), and as a one-shot fallback if residency is acquired anyway after a warm skip (`HandOff::BecomeResident(listener)`, or `instance::listen()` succeeding for `--background`) because the resident process exited in between. The fallback is guarded by `reparent_tried` so a failed pre-handoff attempt is never repeated.

## 2. Startup Control Flow

```text
main()
  ├─ --indexd / --uninstall / --api / --pick-file / --com-check / --restore-explorer / --bench index|list / Route::Explorer
  │    └─ early exit (unchanged, never PPID-relaunched)
  ├─ --hide-uedit32-window <pid>
  │    └─ poll EnumWindows up to 3s for PID, ShowWindow(SW_HIDE), exit 0
  └─ app_main(args)
       ├─ run_shell_host() || run_thumb_host() || run_video_host() -> exit
       ├─ update::wait_for_previous(&text_args())
       ├─ crashlog::init()
       ├─ if args.quit -> exit
       ├─ if !args.embedding && redirection_guard::restart_unguarded() -> flush + exit
       ├─ elevation check & start_unelevated() -> flush + exit
       ├─ if decide_reparent(...) == Relaunch { reparent_tried = true; if win_ppid::relaunch_under_uedit32() -> flush + exit }
       └─ residency / window loop
            ├─ listener acquired (hand_off() -> BecomeResident(listener), or instance::listen() success for --background)
            │    └─ if !args.embedding && !reparent_tried && !win_ppid::has_uedit32_parent()
            │         └─ drop(listener); if win_ppid::relaunch_under_uedit32() -> flush + exit
            └─ HandOff::Done / HandOff::Standalone -> unchanged (D5: those windows keep their launcher as parent)
```

### Why this ordering is required

- **`redirection_guard` & `elevation` first**: Both relaunch `arke.exe` through `explorer.exe` (`IShellDispatch2::ShellExecute`). Running PPID reparenting afterwards ensures the final `arke.exe` process ends up under `uedit32.exe`, not `explorer.exe`.
- **`crashlog::init()` before PPID check**: Ensures both fallback warnings (e.g. UltraEdit not installed) and successful reparent transitions are recorded in `arke.log`, matching `redirection_guard.rs` and `elevation.rs`.
- **Skip warm launches when a resident exists**: With `instance::resident_exists()`, both the normal handoff launch (`args.resident`, not `--background`) and a `--background` launch only talk to the resident named pipe (or exit from `instance::listen()` returning `None`) and exit immediately. Skipping self-relaunch there preserves warm-start latency, while the post-acquisition fallback closes the race window if the resident exits between `resident_exists()` and residency negotiation.
- **Skip `-Embedding`**: COM waits on the launched process PID to register its class object; exiting and respawning would break COM activation.
- **Anti-loop protection**:
  - `win_ppid::relaunch_under_uedit32()` returns `false` immediately when `win_ppid::relaunched()` is true (`--ppid-relaunched` in the leading internal flags) OR when `has_uedit32_parent()` is already true.
  - `parse_args_from()` ignores `win_ppid::RELAUNCHED_ARG` just like `redirection_guard::RELAUNCHED_ARG`, so argument parsing behaves identically in the relaunched process.

## 3. Module Design (`crates/app/src/win_ppid.rs`)

### 3.1 Checking Current Parent Process

- Reuse the `NtQueryInformationProcess(ProcessBasicInformation)` pattern from `win_takeover.rs:1463-1486` on `GetCurrentProcess()` to obtain `InheritedFromUniqueProcessId` (`u32`).
- Resolve the parent PID's executable path via `crate::instance::process_exe(parent_pid)` (or `QueryFullProcessImageNameW`), and verify the file name matches `uedit32.exe` (`eq_ignore_ascii_case`).
- Guard against PID reuse: compare the parent's creation time with this process's (`GetProcessTimes` on both). A parent whose creation time is later than this process is a recycled PID, not the process that started us, so `has_uedit32_parent()` returns `false` for it. If the parent exited or its image name is not `uedit32.exe`, `has_uedit32_parent()` also returns `false`.

### 3.2 Command Line Forwarding & Internal Flags

Reuse UTF-16 command-line tail extraction (same semantics as `redirection_guard::arguments(command_line)`):
- Read `GetCommandLineW()`.
- Slice off `argv[0]` (respecting quoted vs unquoted program name) and leading whitespace.
- Build `lpCommandLine` as: `"<quoted current_exe>" --ppid-relaunched <raw_tail>\0` (or `"<quoted current_exe>" --ppid-relaunched\0` when `raw_tail` is empty).
- The relaunch marker goes first for the same reason `redirection_guard::RELAUNCHED_ARG` does (`redirection_guard.rs:18-21`): a raw tail ending in an unquoted drive root (`"C:\"`) would otherwise swallow an appended argument.

**The order invariant this breaks, and the required fix.** `redirection_guard::relaunched()` (`redirection_guard.rs:146-150`) checks only `args_os().nth(1)`, and `elevation::plan()` (`elevation.rs:71`) reuses it. Once a PPID relaunch prepends its flag, a chain like `--ppid-relaunched --relaunched …` hides `--relaunched` from `nth(1)`; an elevated copy that must never relaunch again (policy-enforced elevation: `elevation::Plan::Standalone`) would attempt another Explorer relaunch, oscillating between Explorer relaunches and PPID relaunches. Required changes:

- Add a shared helper (in `redirection_guard`, used by `win_ppid` and both relaunch guards) that scans the **leading run** of internal flags: `args_os().skip(1).take_while(is_internal_flag).any(|a| a == flag)`, where `is_internal_flag` matches `--relaunched` and `--ppid-relaunched`. `take_while` (not a scan over the whole argv) keeps a positional folder literally named `--relaunched` from being misread.
- `redirection_guard::relaunched()` and `win_ppid::relaunched()` both use it. `parse_args_from()` ignores both flags; it already iterates all arguments, so flag order doesn't matter for parsing.
- Duplicate prefixes are fine: `take_while` handles chains like `--relaunched --relaunched …` (today's guard → elevation chain) and `--ppid-relaunched --relaunched --ppid-relaunched …`.

Expected chains after the fix, each detected by the owning guard: Explorer relaunch → `--relaunched …`; PPID relaunch → `--ppid-relaunched …`; elevation after guard relaunch → `--relaunched --relaunched …`; PPID after guard relaunch → `--ppid-relaunched --relaunched …`.

### 3.2.1 When to Reparent (decision table)

`decide_reparent(ppid_relaunched, embedding, has_ue_parent, elevated, resident_exists) -> Decision`, plus the caller's `reparent_tried` flag. First matching row wins:

| Condition | Action |
|---|---|
| `embedding` | Normal startup (COM waits for this PID to register its class) |
| `ppid_relaunched`, or `has_ue_parent` | Normal startup (already spoofed; marker present with a non-`uedit32.exe` parent falls under the R6 warning) |
| `elevated` (copy stays elevated, `elevation::Plan::Standalone`, #451) | Normal startup (never becomes resident) |
| `resident_exists` (normal handoff and `--background` alike) | Normal startup; the post-acquisition fallback still applies |
| `--no-resident`, cold normal launch, or cold `--background` | Reparent relaunch, then exit |
| Residency acquired anyway (`BecomeResident(listener)` / background `listen()` success) and `!reparent_tried` | Drop listener, reparent relaunch, then exit |

`reparent_tried` mirrors `relaunch_tried` (`main.rs:498`): it is set when the pre-handoff gate actually calls `relaunch_under_uedit32()`, so the post-acquisition fallback never repeats discovery or warnings after a failed pre-handoff attempt, and never fires twice.

### 3.3 Discovering & Acquiring `uedit32.exe`

1. **Existing instance**:
   - Call `EnumProcesses` (dynamic resize or 4096+ PID buffer, reusing the pattern from `uninstall.rs`).
   - Filter PIDs whose `crate::instance::process_exe(pid)` file name is `uedit32.exe` (case-insensitive).
   - Sort PIDs ascending and try `OpenProcess(PROCESS_CREATE_PROCESS, false, pid)` on **every** one in that order until a call succeeds: an elevated `uedit32.exe` refuses the open while a later, non-elevated instance accepts it; "first PID only" would miss that.
2. **Path discovery** (if no usable instance exists):
   - Candidate validation: basename must be `uedit32.exe` (case-insensitive) and path must exist as a regular file (`std::fs::metadata` / `GetFileAttributesW` non-directory).
   - Search order:
     1. `UEBRIDGE_UEDIT32` environment variable (strip outer quotes, resolve full path).
     2. `current_exe().parent().join("uedit32.exe")`.
     3. Registry `SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall` across `HKEY_LOCAL_MACHINE` and `HKEY_CURRENT_USER`, both `KEY_WOW64_64KEY` and `KEY_WOW64_32KEY` views: entries whose `DisplayName` contains `UltraEdit` (case-insensitive), checking `InstallLocation` (`\uedit32.exe`) and `DisplayIcon` (stripping quotes and the trailing `,icon_index`); plus `SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\uedit32.exe` default value across the same 4 root/view combinations. Note: `win.rs::read_reg_string` (plain `RegGetValueW`, no view selection, no subkey enumeration) covers only the `App Paths` value in the caller's default view; the `Uninstall` scan needs a new helper (`RegEnumKeyExW` over the key opened with `KEY_WOW64_*` access, then per-key reads). Dedupe candidates case-insensitively on the full path.
     4. `%ProgramFiles%\IDM Computer Solutions\UltraEdit\uedit32.exe` and `%ProgramFiles(x86)%\IDM Computer Solutions\UltraEdit\uedit32.exe`.
3. **Auto-start & secondary window hiding**:
   - Spawn `uedit32.exe` via `CreateProcessW` with `STARTF_USESHOWWINDOW` + `SW_HIDE`, `lpCurrentDirectory` = `uedit32.exe`'s directory.
   - Spawn helper `current_exe --hide-uedit32-window <pid>` (with `SW_HIDE` / `CREATE_NO_WINDOW`) to poll `EnumWindows` for up to 300 * 10ms = 3s and `ShowWindow(hwnd, SW_HIDE)` on any visible top-level window belonging to `<pid>`, stopping early if `<pid>` exits. Windows UE creates after those 3s stay visible; accepted for now.
   - Verify the new process is alive before treating it as a parent (`WaitForSingleObject(hProcess, 0)` / `GetExitCodeProcess`): UltraEdit is single-instance, so a second start can forward to the running copy and exit, and a dead PID used as parent would silently produce an orphaned tree (AC1 fails with no error). Retry `OpenProcess(PROCESS_CREATE_PROCESS, false, ue_pid)` only while the process is alive; if it exited, warn and fall back (R6) instead of using the dead PID.
   - Close the original `PROCESS_INFORMATION` handles (`hThread`, `hProcess`) once the parent handle is held.

### 3.4 Extended `CreateProcessW` & Cleanup

- Allocate an attribute buffer (e.g., `Vec<u8>` aligned or `HeapAlloc` / `Vec<u64>`) sized by the first `InitializeProcThreadAttributeList(None, 1, None, &raw mut size)` call.
- Use an RAII guard (`Drop`) that calls `DeleteProcThreadAttributeList` once initialized so early error returns never leak attribute-list resources.
- Call `UpdateProcThreadAttribute` with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` and `&raw const parent_handle` (`size_of::<HANDLE>()`).
- Call `CreateProcessW` with:
  - `lpApplicationName`: `current_exe`
  - `lpCommandLine`: mutable UTF-16 buffer (`PWSTR`)
  - `bInheritHandles`: `false`
  - `dwCreationFlags`: `EXTENDED_STARTUPINFO_PRESENT`
  - `lpCurrentDirectory`: current working directory (`current_dir()`)
  - `lpStartupInfo`: `&raw const siex.StartupInfo` (`siex.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32`)
- On success, call `AllowSetForegroundWindow(ASFW_ANY)` before spawning (matching `redirection_guard::relaunch`) so the relaunched `arke.exe` can take focus, close child `hProcess`/`hThread`, log info, flush `crashlog`, and return `true` so `app_main` exits.
- On any failure, log `log::warn!` with reason (including an auto-started `uedit32.exe` that exited before it could be used as parent) and return `false` so `app_main` proceeds normally. On success, log `log::info!` with the chosen `uedit32.exe` PID and where it was found (running / env / sibling / registry / Program Files), so field reports are diagnosable.

## 4. Compatibility & Lint Constraints

- Every `unsafe` block must carry an accurate `// SAFETY: ...` comment (`undocumented_unsafe_blocks = "deny"`).
- No `unwrap()` / `expect()` in production code (`unwrap_used = "warn"`, `expect_used = "warn"`).
- No `print!` / `eprintln!` (`print_stdout = "deny"`, `print_stderr = "deny"`).
- Keep all pure logic (leading-flag scan, arg prefix/tail parsing, `DisplayIcon` / `InstallLocation` parsing, `uedit32.exe` basename check, path candidate deduplication, reparent decision table) decoupled from Win32 side effects so it can be exhaustively unit-tested on CI without requiring UltraEdit to be installed.
- The module doc comment states the rationale (Arke runs as UltraEdit's companion process; the parent is set so UE's process-tree tooling and the UE workflow treat Arke as its child). `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` plus a hidden editor instance is a pattern some security tooling flags; the doc should make the legitimate intent explicit for reviewers.
