# Spoof arke.exe PPID to uedit32.exe

## Goal

Ensure long-lived `arke.exe` instances (resident background process and standalone window processes) run with `uedit32.exe` as their Windows parent process (`ParentProcessId`) via a pure Rust Win32 implementation, while falling back to normal startup with a warning log when `uedit32.exe` cannot be found, opened, or launched.

## Background

- `crates/app` already enables `windows = "0.62"` features `Win32_System_Threading`, `Win32_System_ProcessStatus`, `Win32_System_Registry`, `Win32_UI_WindowsAndMessaging`, and `Wdk_System_Threading`.
- Existing code in `crates/app/src/main.rs` already performs early self-relaunch in `app_main`:
  - `redirection_guard::restart_unguarded()` (`crates/app/src/main.rs:483`) and `elevation::start_unelevated()` (`crates/app/src/main.rs:499,546`) both relaunch via Explorer COM (`IShellDispatch2::ShellExecute` in `crates/app/src/redirection_guard.rs:264-322`), which resets the child's parent process to `explorer.exe`.
  - `args.embedding` (`-Embedding` COM activation) must not exit-and-relaunch because COM waits for the activated PID to register its class.
  - Synchronous CLI entry points in `main()` (`--indexd`, `--uninstall`, `--api`, `--pick-file`, `--com-check`, `--restore-explorer`, `--bench index|list`, Explorer route) exit before `app_main`; `--quit` and internal stdio-piped hosts (`--shell-host`, `--thumb-host`, `--video-host`) exit or run inline in `app_main`.
  - When a resident `arke.exe` already exists, normal launches send the request via `hand_off(&request)` (`crates/app/src/main.rs:532`) and exit quickly.
- Existing helpers available for reuse:
  - `win_takeover.rs:1463-1486` (`NtQueryInformationProcess` + `PROCESS_BASIC_INFORMATION` to read parent PID)
  - `instance.rs:625-647` (`process_exe(pid)` via `QueryFullProcessImageNameW`) and `instance::resident_exists()`
  - `uninstall.rs:456-509` (`EnumProcesses` process enumeration)
  - `redirection_guard.rs:113-142` (raw UTF-16 `GetCommandLineW()` tail extraction preserving quirks such as `"C:\"`)
  - `win.rs:2805-2852` (`read_reg_string`: `RegGetValueW` without WOW64 view selection or subkey enumeration; it covers only the `App Paths` default value in the caller's view — the `Uninstall` scan needs a new enumeration helper)

## Requirements

- **R1 (Self PPID Check & Spoof Relaunch)**: When `arke.exe` starts in a mode that will become the resident process (`--background` or cold normal start when no resident exists) or run standalone (`--no-resident`), and its current parent process image name is not `uedit32.exe` (case-insensitive), it must relaunch itself with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` pointing to a `uedit32.exe` process handle and exit cleanly.
- **R2 (Pure Rust Built-in Implementation)**: Implement all `uedit32.exe` discovery, auto-start, window hiding, parent verification, and extended-startup process creation directly inside `crates/app` using Win32 APIs (`windows 0.62`), with no runtime dependency on an external `UeBridgeLauncher.exe`.
- **R3 (Relaunch Ordering & Loop Safety)**:
  - PPID relaunch must run **after** `crashlog::init()`, `redirection_guard::restart_unguarded()`, and `elevation::start_unelevated()` so Explorer COM relaunches do not overwrite the `uedit32.exe` parent, and logs are persisted via `crashlog::flush`.
  - PPID relaunch must run **before** binding the resident named-pipe listener (`instance::listen()` / `hand_off` becoming resident) or creating any GPUI window.
  - If residency is acquired anyway after the pre-handoff gate was skipped as warm, because the resident process exited in between (`HandOff::BecomeResident(listener)`, or `instance::listen()` succeeding for `--background`), drop the listener before relaunching so the relaunched copy can bind residency. This recovery runs at most once per start (`reparent_tried`, mirroring `relaunch_tried` at `main.rs:498`) and never repeats discovery/warnings after a failed pre-handoff attempt.
  - Pass an internal guard flag (e.g. `--ppid-relaunched`) stripped by `parse_args_from` so a single invocation never enters an infinite relaunch loop.
- **R4 (Skip Non-Eligible Entry Points)**: Do not self-relaunch for early CLI commands (`--indexd`, `--uninstall`, `--api`, `--pick-file`, `--com-check`, `--restore-explorer`, `--bench index|list`), `--quit`, `-Embedding`, internal hosts (`--shell-host`, `--thumb-host`, `--video-host`), or the internal UE window-hider command. Also skip when the copy won't become a long-lived resident/standalone process: warm launches while a resident `arke.exe` already exists (normal handoff and `--background` alike), and copies that stay elevated (`elevation::Plan::Standalone`, #451 — they never become resident).
- **R5 (`uedit32.exe` Discovery & Auto-Start)**:
  - First enumerate running processes for image name `uedit32.exe` (case-insensitive), sort PIDs ascending, and try `OpenProcess(PROCESS_CREATE_PROCESS)` on every PID in that order until one succeeds (an elevated instance refuses the open while a later, non-elevated one may accept it).
  - If none is available, locate `uedit32.exe` in order:
    1. `UEBRIDGE_UEDIT32` environment variable;
    2. Same directory as `arke.exe`;
    3. Registry `Uninstall` keys (`HKLM` and `HKCU`, 64-bit and 32-bit views) where `DisplayName` contains `UltraEdit` (`InstallLocation` / `DisplayIcon`), plus `App Paths\uedit32.exe`;
    4. `%ProgramFiles%\IDM Computer Solutions\UltraEdit\uedit32.exe` and `%ProgramFiles(x86)%\IDM Computer Solutions\UltraEdit\uedit32.exe`.
  - Auto-start `uedit32.exe` with `STARTF_USESHOWWINDOW` + `SW_HIDE`, leave it running for future reuse, and hide any visible top-level windows belonging only to that auto-started PID via a short-lived non-blocking internal helper (`--hide-uedit32-window <pid>`).
  - Verify the auto-started `uedit32.exe` is still alive before using it as the parent: UltraEdit is single-instance, and a second start can forward to a running copy and exit; a dead PID as parent would slip through silently. On exit or failed open, warn and fall back (R6).
- **R6 (Graceful Fallback)**: If enumerating/opening `uedit32.exe`, locating/auto-starting `uedit32.exe`, or spawning `arke.exe` with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` fails, log a clear warning (`log::warn!`) and continue normal `arke.exe` startup without blocking the user. A copy that already carries the PPID-relaunch marker **is** the relaunch result: it proceeds normally and silently; the warning applies only when the marker is present but the parent is still not `uedit32.exe`.
- **R7 (Argument & CWD Preservation)**: Preserve the original raw command-line tail (`GetCommandLineW()`, including drive root `"C:\"` and non-UTF-8 arguments) and working directory when relaunching `arke.exe`.

## Decisions

| ID | Decision |
|----|----------|
| D1 | Scope is Goal A (`arke.exe` itself hangs under `uedit32.exe`); child launching in `WinShell::open`/`OpenWith`/`run_program` is unchanged. |
| D2 | Pure Rust Win32 implementation in `crates/app`; no external `UeBridgeLauncher.exe` dependency. |
| D3 | Graceful fallback on failure: log warning and continue normal startup rather than hard-failing. |
| D4 | Keep warm launches fast when a resident `arke.exe` already exists (normal handoff and `--background` alike); ensure cold/resident/standalone `arke.exe` relaunches under `uedit32.exe`. |
| D5 | Reparenting covers resident/standalone-eligible launches only. Copies that won't outlive the moment as resident/standalone processes — windows that stay elevated (`elevation::Plan::Standalone`, #451) and standalone windows opened because the resident is unresponsive (`HandOff::Standalone`) — keep their launcher as parent. |

## Acceptance Criteria

- [x] AC1: Cold-starting `arke.exe` (normal, `--background`, or `--no-resident`) when `uedit32.exe` is running or discoverable results in the live resident/standalone `arke.exe` having `uedit32.exe` as its `ParentProcessId` (cold = no resident existed when the reparent gate ran; warm launches are covered by AC5).
  - Live 2026-12-01: resident 89736 → parent 72528 (UE already running); standalone `--no-resident` window 79660 → parent 95472 (UE), real GPUI window shown.
- [x] AC2: When no `uedit32.exe` is running, `arke.exe` auto-starts `uedit32.exe` hidden, leaves it resident for reuse, hides only the auto-started PID's top-level window without blocking `arke.exe` startup, and runs under that `uedit32.exe` PID.
  - Live 2026-12-01: auto-started UE 92612 (`MainWindowHandle=0`, hidden), resident 89420 → parent 92612; a later launch reused the same UE instead of starting another.
- [x] AC3: When `uedit32.exe` is unavailable or `CreateProcessW` with parent attribute fails, `arke.exe` logs a warning and still starts normally without entering a relaunch loop.
  - Live 2026-12-01: `UEBRIDGE_UEDIT32` pointed at an unstartable dummy → exact warn ("could not be started, or exited at once: running without it as this copy's parent"), resident ran normally under its original parent, no relaunch loop.
- [ ] AC4: When `redirection_guard` or `elevation` relaunches `arke.exe`, the resulting unelevated/unguarded `arke.exe` still ends up parented by `uedit32.exe` (unless blocked by policy/unavailable UE, in which case it logs and runs normally).
  - Not live-verified: the chain enters through the Inno-installed RedirectionGuard mitigation or an elevated shell; the ordering is covered by design/spec review but has no live evidence yet.
- [x] AC5: Command-line parsing and raw parameter forwarding preserve flags (`--background`, `--new-window`, `--after-update <pid>`, `"C:\"` drive roots) and ignore the internal PPID-relaunch marker; `--hide-uedit32-window <pid>` exits early without touching `arke.log` or residency; a warm launch handing off to an existing resident (normal or `--background`) never reparents and delivers its request unchanged.
  - Live 2026-12-01: warm `--background` with resident present exited 0 without discovery or reparent; marker parsing covered by `the_ppid_relaunch_marker_is_not_a_path` plus `redirection_guard` leading-run tests.
- [x] AC6: `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo shear`, `typos`, and workspace tests pass.
  - Locally green: `cargo fmt --all --check`, `cargo clippy -p arke-app --bins -- -D warnings`, targeted tests (`win_ppid` 8, `redirection_guard` 6, `arg_tests` 15, `--test-threads=1`). Workspace-wide clippy's only failure is pre-existing user WIP lint in `tests_tabs.rs` (uncommitted, unrelated); `typos` / `cargo-shear` are not installed locally — CI covers the full set.

## Out of Scope

- Spoofing PPID of external files/apps opened by Arke (`WinShell::open`, `OpenWith`, `run_program`, `open_terminal`, `run_in`).
- Changing `shell_host`, `thumb_host`, `video_host`, or `arke-indexd` child IPC to spoof direct PPID away from `arke.exe`.
- Relaunching `-Embedding` COM activations (COM requires the launched PID to register the class; once a resident `arke.exe` exists under `uedit32.exe`, COM forwards to it).
- Hard-failing / showing blocking error MessageBoxes when `uedit32.exe` is absent.
- Reparenting windows that are not resident/standalone-eligible: elevated `elevation::Plan::Standalone` windows and `HandOff::Standalone` fallback windows keep their launcher as parent (D5).
