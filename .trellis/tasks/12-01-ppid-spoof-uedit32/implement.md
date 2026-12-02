# Implementation Plan: Spoof arke.exe PPID to uedit32.exe

## Ordered Checklist

1. **Extract / coordinate relaunch prefix handling** (`crates/app/src/redirection_guard.rs`, `crates/app/src/win_ppid.rs`)
   - Add a shared `leading_internal_flag(args, flag)` helper in `redirection_guard`: scans `args_os().skip(1).take_while(internal flag: --relaunched | --ppid-relaunched).any(|a| a == flag)`. `take_while` keeps a positional folder literally named `--relaunched` from being misread.
   - `redirection_guard::relaunched()` uses it (its `nth(1)` check is what `elevation::plan()` relies on at `elevation.rs:71`); `win_ppid::relaunched()` uses it too. Without this, a PPID relaunch hides `--relaunched` from `nth(1)` and an elevated copy that must not relaunch again (`elevation::Plan::Standalone`) can oscillate between Explorer and PPID relaunches.
   - Unit tests: each flag alone; both orders (`--ppid-relaunched --relaunched`, `--relaunched --ppid-relaunched`); duplicates; a folder argument literally named `--relaunched` after a non-internal argument (must not count).

2. **Implement `crates/app/src/win_ppid.rs`**
   - Pure helper functions (fully unit-tested):
     - `decide_reparent(ppid_relaunched, embedding, has_uedit32_parent, elevated, resident_exists)` decision table (design §3.2.1), plus the caller's `reparent_tried` for the post-acquisition fallback: Skip (embedding, already spoofed, staying elevated, warm with a resident) vs Relaunch (cold `--no-resident`, cold normal, cold `--background`).
     - `build_relaunch_command_line(exe, raw_command_line)` preserving raw UTF-16 tail (including `"C:\"` drive roots and lone surrogates).
     - `parse_display_icon`, `install_location_candidate`, `has_uedit32_basename`, `parse_pid_arg`.
   - Win32 runtime functions (each `unsafe` block documented with `// SAFETY:`):
     - `has_uedit32_parent()` via `NtQueryInformationProcess(ProcessBasicInformation)` + `instance::process_exe`.
     - `find_existing_uedit32_parent()` via `EnumProcesses` + `instance::process_exe` + `OpenProcess(PROCESS_CREATE_PROCESS)` tried on every enumerated PID in ascending order (an elevated instance refuses the open; a later one may accept).
     - `resolve_uedit32_path()` following the 4-tier search order (`UEBRIDGE_UEDIT32`, exe sibling, Registry `Uninstall` 32/64 HKLM/HKCU + `App Paths`, `ProgramFiles`/`ProgramFiles(x86)`). The `Uninstall` scan needs a new registry enumeration helper (`RegEnumKeyExW` + `KEY_WOW64_*`); `win::read_reg_string` only covers `App Paths` in the default view.
     - `spawn_hidden_uedit32()` (verify the child is still alive before using it as parent; UltraEdit may forward to a running instance and exit) + `spawn_window_hider()` (`--hide-uedit32-window <pid>`) + `run_window_hider_cli(pid)`.
     - `create_process_with_parent()` using `STARTUPINFOEXW` + `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` + RAII cleanup guard.
     - `relaunch_under_uedit32()` orchestrator returning `bool` (logs warning and returns `false` on any failure).

3. **Integrate into `crates/app/src/main.rs`**
   - Declare `mod win_ppid;`.
   - Handle `win_ppid::HIDE_WINDOW_ARG` (`--hide-uedit32-window`) early in `main()` before `app_main()` (before `crashlog::init()`).
   - Strip `win_ppid::RELAUNCHED_ARG` (`--ppid-relaunched`) in `parse_args_from()` and add unit test in `arg_tests`.
   - Insert the gate in `app_main()` after the elevation block (`main.rs:492-502`) and before residency negotiation starts at `let linger = shell_window(&args)` (`main.rs:503`): `let mut reparent_tried = false;` set when `win_ppid::relaunch_under_uedit32()` is actually called; on `true`, `crashlog::flush(Duration::from_millis(200))` and return.
   - Post-acquisition fallback, both places where a listener is kept: `HandOff::BecomeResident(listener)` (`main.rs:552`) and the `--background` `instance::listen()` success arm (`main.rs:508-510`). If `!args.embedding && !reparent_tried && !win_ppid::has_uedit32_parent()`: drop the listener, flush, relaunch, return.

4. **Tests & Verification**
   - Unit tests for pure logic in `win_ppid.rs`, `redirection_guard.rs`, and `main.rs` (`arg_tests`), including: decision-table rows; a warm launch (normal and `--background`) with a resident present never reparents nor runs UE discovery; `--hide-uedit32-window` exits without touching the log.
   - Integration / conditional live test: verify the attribute-list spawn against a dummy target exe so PPID spoofing itself is tested without UltraEdit installed; with `UEBRIDGE_UEDIT32` / an existing `uedit32.exe`, check the live process tree. Also cover "auto-started UE exits immediately" (single-instance forward): warn once, normal startup, no loop.
   - Run full workspace validation:
     - `cargo fmt --all --check`
     - `cargo clippy --locked --workspace --all-targets -- -D warnings`
     - `cargo test -p arke-app -- --test-threads=1` (no `[lib]` target here, so no `--lib`; don't pipe output through `tail`, it swallows the exit code). CI parity: `cargo nextest run --locked --workspace --profile ci` when nextest is installed.
     - `cargo shear` / `typos` (if installed locally)
     - Live manual/PowerShell verification of `target\debug\arke.exe` (or release) process tree parented by `uedit32.exe` when `uedit32.exe` is available, and graceful fallback log when unavailable.

## Risky Files & Rollback Points

- `crates/app/src/main.rs`: startup ordering changes can affect resident hand-off, `--background`, `--after-update`, or `-Embedding`. Keeping changes isolated behind `win_ppid` calls makes rollback trivial.
- `crates/app/src/redirection_guard.rs`: changing `relaunched()` prefix detection affects Explorer relaunch guard; preserve existing single-flag test coverage and add combined-flag tests.
