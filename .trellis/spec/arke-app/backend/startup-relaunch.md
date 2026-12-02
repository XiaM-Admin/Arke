# Startup & Relaunch Ordering

Windows-only `arke-app`. Sources: `crates/app/src/main.rs` (`app_main`), `redirection_guard.rs`, `elevation.rs`, `win_ppid.rs`.

## 1. Scope / Trigger

Read this before adding any startup-time relaunch, process reparenting, or early-exit entry point, and before touching `parse_args_from`, `redirection_guard::relaunched()`, or `elevation::plan()`.

## 2. Ordering Contract (`app_main`)

The order is load-bearing; do not reorder without re-reading the reasons:

1. Internal hosts (`--shell-host`, `--thumb-host`, `--video-host`) return first.
2. `update::wait_for_previous` (auto-update hand-off).
3. `crashlog::init()` — every relaunch below logs here; flush before exiting (`crashlog::flush(Duration::from_millis(200))`).
4. `--quit` handled and returns.
5. `redirection_guard::restart_unguarded()` — relaunches through Explorer COM (`IShellDispatch2::ShellExecute`), so the new copy's parent is `explorer.exe`.
6. `elevation::plan()` / `start_unelevated()` — same Explorer COM relaunch path.
7. `win_ppid` reparent gate — relaunches under `uedit32.exe` via `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS`.
8. Residency negotiation (`instance::listen()` / `hand_off()`) and only then the GPUI window.

Rules:

- A reparenting relaunch runs **after** any Explorer COM relaunch, or the shell becomes the final parent again.
- A relaunch that happens before residency must **drop the named-pipe listener first** so the replacement can bind residency; if the relaunch fails and this copy stays, call `instance::listen()` again.
- Warm launches never relaunch: when `instance::resident_exists()`, both a normal handoff launch and a `--background` copy only talk to the resident pipe and exit. Recovery if the resident dies in between is one-shot (`reparent_tried`, mirroring `relaunch_tried`).
- `-Embedding` COM copies never relaunch: COM waits for this PID to register its class.
- Copies that stay elevated (`elevation::Plan::Standalone`, #451) never relaunch and never become resident.

## 3. Internal Relaunch Flags (contract)

Flags: `--relaunched` (`redirection_guard::RELAUNCHED_ARG`) and `--ppid-relaunched` (`win_ppid::RELAUNCHED_ARG`).

- **Placement**: a relaunch writes its flag **first**, before the original raw command-line tail. The tail may end in a drive root (`"C:\"`) and would swallow an appended argument.
- **Detection**: use `redirection_guard::leading_internal_flag(args_after_program_name, flag)`. It scans only the **leading run** with `take_while` over the known internal flags. Chains in any order and repeats are fine; a positional folder later in argv literally named `--relaunched` is a folder, not a marker.
- **Never** detect with `args_os().nth(1)` — it breaks as soon as another relaunch prepends its flag, and `elevation::plan()` reuses `relaunched()` (an elevated copy that must not relaunch again would oscillate between Explorer and PPID relaunches). Never scan the whole argv either.
- `parse_args_from()` must ignore every internal flag, or it turns into a folder path.

## 4. Validation & Error Matrix

| Condition | Behavior |
|---|---|
| Relaunch marker present, parent as expected | Normal startup, silent |
| Marker present, parent not as expected | One `log::warn!`, normal startup |
| UE missing / unopenable / spawn failed / auto-start forwarded and exited | One `log::warn!`, normal startup, no relaunch loop |
| Residency acquired after a warm skip, not spoofed, gate never tried | Drop listener, relaunch once, exit |
| Warm launch with a live resident (normal or `--background`) | No discovery, no relaunch |
| Elevated copy (`Plan::Standalone`) or `-Embedding` | No relaunch |

## 5. Gotcha: process-handle access rights

`WaitForSingleObject` on a handle opened with only `PROCESS_CREATE_PROCESS` returns `WAIT_FAILED` (not `WAIT_TIMEOUT`) — it reads as "already exited". Use the `hProcess` returned by `CreateProcessW` (full access) or open with `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE` for liveness checks, and open the parent handle with `PROCESS_CREATE_PROCESS` only (all the parent attribute needs).

## 5a. Gotcha: reparented copies need `DETACHED_PROCESS` and full `GetProcessTimes` buffers

Both were found by live end-to-end verification against a real UltraEdit; without them the relaunched copy dies silently.

- **Console subsystem under a GUI parent**: `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` pointing at a GUI program (`uedit32.exe`) makes a console-subsystem child (every debug build — `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`) fail DLL initialization with `0xC0000142` (`STATUS_DLL_INIT_FAILED`) before any Rust code runs. Pass `DETACHED_PROCESS` in `dwCreationFlags`; GUI-subsystem builds (release) ignore it.
- **`GetProcessTimes` writes all four out parameters**: passing `null_mut()` for the unused exit/kernel/user times is an access violation inside `KernelBase.dll` (`0xC0000005`) at a fixed address — not a quiet no-op. Always pass four valid `FILETIME` buffers (see `win_ppid::creation_time`).

A relaunch whose child exits immediately leaves no log line of its own: the child's stderr is gone before `crashlog::init` when it dies at DLL init, so diagnose from the parent side — wait on `hProcess` right after `CreateProcessW` and log `GetExitCodeProcess`.

## 6. Tests Required

- `redirection_guard`: leading-run scan (each flag, both orders, repeats, folder named like a flag after a real argument).
- `arg_tests`: `--ppid-relaunched` alone and after `--relaunched` is not a path.
- `win_ppid`: full reparent decision table; command-line preservation (`"C:\"`, lone surrogates); spawn mechanism test asserting `InheritedFromUniqueProcessId`.
- Warm launch with a resident present: no reparent and no UE discovery.

## 7. Wrong vs Correct

Wrong — flag detection that assumes one flag:

```rust
std::env::args_os().nth(1).is_some_and(|arg| arg == RELAUNCHED_ARG)
```

Correct — leading-run scan shared by every guard:

```rust
leading_internal_flag(std::env::args_os().skip(1), RELAUNCHED_ARG)
```

Wrong — relaunching while holding the pipe:

```rust
if win_ppid::relaunch_under_uedit32() { return; } // listener still held: new copy can't bind
```

Correct — free the pipe first, re-listen if the relaunch fails:

```rust
drop(listener);
if win_ppid::relaunch_under_uedit32() { flush(); return; }
match instance::listen() { Some(listener) => Some(listener), None => return }
```
