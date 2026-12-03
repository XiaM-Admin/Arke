# Research: Enumeration/cache tests, benchmark harness and relevant history

- **Query**: Find existing tests, benchmark harnesses, specs and task history for the Windows enumeration adapter, persistent storage patterns and service ownership; distinguish proven code behavior from measured performance.
- **Scope**: Internal, exact areas delegated for network-share browsing research. No implementation, task activation, tests, benchmarks or git operations executed.
- **Date**: 2026-12-03
- **Repository root**: `C:/Users/14244/Desktop/Code/Arke`

## Findings

### Files Found

| File Path | Description |
|---|---|
| `crates/core/src/winfs.rs:1182-1296` | Adapter parity, path/error/fallback/network classification/time tests. |
| `crates/core/src/winfs.rs:1457-1538` | Network-provider watch fallback regressions, relevant when diagnosing repeated relists. |
| `crates/core/src/search.rs:1052-1113,1136-1199` | Index reuse, skipped-directory walks, hang cancellation and parallel network directory enumeration. |
| `crates/core/src/fake.rs:135-163,201-215,262-276` | Delays/hangs/read counters and UI-thread guarding. |
| `crates/core/src/fs.rs:554-571` | Temporary replacement content/cleanup test. |
| `crates/core/src/thumb_cache.rs:552-615,633-724` | Memory/disk reload, key invalidation, corrupt/wrong-key miss, caps, clear, failed-source behavior. |
| `crates/core/src/index_service.rs:2379-2445,2606-2634,2910-2999` | Saved-versus-current distinction, passive/offline behavior, newer/damaged/old-format saves. |
| `crates/app/src/bench_list.rs` | Headless production adapter + sort benchmark; mutates the supplied folder. |
| `crates/app/src/bench.rs:1-10,78-128` | Startup/scroll window benchmark phases and frame reports. |
| `.github/perf/bench.ps1:1-34,55-105` | Alternating builds, warmups, medians on a generated local folder. |
| `.github/workflows/perf.yml:3-19,147-168` | Windows CI performance workflow. |
| `CHANGELOG.md:104-116,459-491` | Provider relist, mapped reconnect, thumbnail persistence and NAS traversal history. |

### Code Patterns

#### 1. Existing adapter tests and what they actually establish

| Test anchor | Verified test intent from source | Limit |
|---|---|---|
| `winfs.rs:1182-1233`, `listing_matches_std` | Temp directory with five children: file, CJK-named file, subfolders, junction; names/kinds/size/modified/created/attributes match std; empty/missing handling. | Local Windows directory, not 7,000+ SMB children; no performance assertion. |
| `winfs.rs:1235-1244`, `a_path_with_a_nul_is_refused` | NUL rejected as InvalidInput. | Not long-path parity. |
| `winfs.rs:1246-1270`, `unsupported_large_fetches_fall_back_to_std` | Error classification and manually inserted per-volume unsupported flag; std fallback succeeds; UNC versus drive-letter volume keys. | Does not induce a real NAS/provider rejection. Shared static set is temporarily modified inside the test. |
| `winfs.rs:1272-1281`, `network_paths_are_told_by_the_path_or_the_drive_type` | UNC/verbatim UNC recognized; verbatim local/device/relative paths excluded; system drive local. | No actual mapped-network-drive fixture or disconnected-share timing. |
| `winfs.rs:1283-1296`, `file_times_match_std` | FILETIME conversion agrees with std and supports 1601. | Serialization of Entry times is not covered by a listing cache. |
| `winfs.rs:1461-1488`, `extended_records_fall_back_only_when_unsupported` | Watch API fallback classification. | Change-notification logic, not enumeration throughput. |
| `winfs.rs:1490-1538`, `unreadable_extended_records_switch_the_watch_to_plain_ones` | A provider accepting extended watches but returning a different record layout triggers one rescan and plain mode thereafter, remembered per volume. | Synthetic record parsing, not a live share or claim about the reported delay. |

No dedicated long-path-large-fetch parity test, real UNC 7,000-item listing benchmark, or direct SMB request-count instrumentation was found in these adapter tests.

#### 2. Recursive search reuse tests

- `search.rs:1052-1089`: `indexed_network_folders_are_not_walked` asserts **zero** `FakeFs.read_dir` calls for an index-covered network root; a local search still walks.
- `search.rs:1092-1113`: `folders_the_index_skips_are_walked` asserts exactly one read for the missing subtree.
- `search.rs:1136-1173`: `a_cancelled_walk_does_not_wait_for_stuck_listings` hangs a fake UNC listing and asserts coordinator completion within two seconds after cancellation, then releases the fake hang.
- `search.rs:1175-1199`: `network_folders_are_listed_several_at_once` hangs one child directory and checks the other reads start. This validates parallelism **between directories**, not acceleration of a single directory's enumeration.
- Relevant constants are eight network workers and a two-million-item walk cap (`search.rs:39-47`); no more than 5,000 hits are sent (`37-38`). These limits belong to recursive search, not the completeness of ordinary folder browsing.

`FakeFs` offers delay, hang, release and `read_dir_calls` (`fake.rs:135-163`). The delay/hang happens before a listing is returned; its iterator then yields cloned in-memory entries (`201-215,262-269`). This fake does not model Win32 buffering, per-entry SMB latency or the transport. For per-entry streaming, the main agent's service tests include a specialized `SlowIterFs` (`service.rs:1143` test entry point); that suite was not broadly reviewed here.

#### 3. Persistence tests and reusable contracts

- `fs.rs:560-571`: `a_replaced_file_has_the_new_content_and_no_temporary_file_is_left` checks complete replacement and absence of temp after success. It does not simulate power loss or two writers.
- `thumb_cache.rs:553-568`: `a_second_load_comes_from_memory_and_then_from_disk` creates a **new cache object in the same test process** to simulate empty-memory restart. Its "new process" comment is conceptual; it does not spawn a second OS process.
- `thumb_cache.rs:571-615`: edited source/another size invalidates a key; wrong-key, truncated and foreign files read as misses.
- `thumb_cache.rs:634-724`: old-entry trimming, writes count toward cap, clear, abandoned clear cleanup and failed-source-does-not-store tests.
- `settings.rs:2342-2363`: `an_older_write_never_replaces_a_newer_one` checks change-number ordering under a process-local mutex through sequential calls. It is not a simultaneous-process file-lock test.
- `paths.rs:103-131`: files stay under their expected roots, no file writes, no test environment mutation.
- `global_search.rs:1623-1633`: `a_remapped_drive_letter_gets_its_own_cache` asserts the network-index filename depends on target share and ignores target case.
- `index_service.rs:2379-2415`: `items_come_from_the_index_only_while_it_is_current` explicitly refuses restart-loaded results as a recursive-walk replacement until live catch-up finishes; also checks lost-event invalidation.
- `index_service.rs:2417-2431`: capped/truncated index cannot substitute for the walk.
- `index_service.rs:2433-2445`: offline rewalk preserves prior index rather than replacing it with an empty one.
- `index_service.rs:2606-2634`: passive mode loads saved results, performs no listing and installs no watch.
- `index_service.rs:2910,2939,2967`: separate tests choose the newer saved header, fall back from damaged new save, and rebuild a previous-format index.

The current task introduces no persistent directory cache yet, so its restart/currentness/corruption/concurrent-process behavior has no corresponding implementation-specific tests. Existing tests are precedents, not proof of a future design.

#### 4. Critical benchmark safety: `--bench list` is not read-only

The existing headless benchmark really exercises `RealFs.read_dir` and `SortSpec::default().sort` (`bench_list.rs:109-122`), exposing `list_enumerate_ms`, `list_sort_ms`, `list_total_ms`, and peak working set (`76-90`). It bypasses directory service caching/publication/UI, so it can isolate adapter + Entry construction versus sorting, not first useful display.

**Do not point it at the user's real share without an explicit decision about writes.**

- Target size is **100,000 entries** (`bench_list.rs:25-30`).
- `measure` unconditionally calls `fill(&dir, ITEMS)` before timing (`94-105`).
- `fill` creates the directory, counts existing items, and writes new files/subdirectories until that count (`136-166`), using four writers.
- A supplied folder is **not deleted afterwards**; only the automatically created temporary folder is removed (`5-7,94-105`).
- Consequently passing a 7,000-entry user folder would attempt to add roughly 93,000 items. This research did not run that command.
- Its preparatory `std::fs::read_dir` plus file creation also means the subsequent timed enumeration is not a controlled cold-network-cache measurement.

Window modes `--bench startup|scroll|scroll-grid` are defined in `bench.rs:1-10`; startup ends when `listing_ready` is true (`78-98`). The module reports loading/scroll frame intervals and row-build timing (`117-128`). The main agent owns exact Explorer readiness/timing interpretation. Existing startup measurement is not, by itself, a first-usable-partial-display contract.

CI harness characteristics:

- `.github/perf/bench.ps1:31-34` uses a local temp `perf-100k` folder and sets `ARKE_NO_FOLDER_HANDLER=1`.
- One discarded warmup per build, then five default rounds alternating order, comparing medians (`4,11-14,20,89-105`).
- Separate headless listing and window startup runs (`55-86`); the latter passes `--no-resident`.
- Time warning threshold defaults to 20% plus 10 ms; memory 15% plus 8 MiB (`23-27`). These are regression-gate thresholds, not user-facing performance goals.
- `.github/workflows/perf.yml:147-168` runs it on Windows. It contains no specific UNC/NAS fixture.

`CONTRIBUTING.md:20-31` documents `cargo nextest run --workspace`, `cargo lint`, `cargo fmt --all`. For future authorized validation, adapter tests are in package `arke-core` and Windows-gated through `winfs`; the pinned toolchain is 1.100.0 (`rust-toolchain.toml:2-6`). Nothing was built or executed in this planning-only research.

#### 5. Relevant history and specs

**Current task**: `.trellis/tasks/12-03-network-share-browsing/prd.md` records the >7,000 children / >=5 s report and explicitly says no measurements exist. It requires complete live-refresh agreement, separate first-useful/complete/final-display timings, navigation cancellation and no regressions. The user subsequently accepted stale-first restart display and clarified numeric list type-to-select as the primary workflow; earlier draft line numbers and open questions are superseded by that PRD. `task.py current --source` returned none in this session; the task was not activated.

**Changelog history, not new performance evidence**:

- `CHANGELOG.md:104-116`: 0.10.2 NAS repeated-reload/address-bar-flicker fix (#536); corresponding watch record tests at `winfs.rs:1490-1538`.
- `CHANGELOG.md:459-465`: 0.6.1 reconnects remembered mapped drives after restart; current implementation is `win_net.rs:289-305`.
- `CHANGELOG.md:471-478`: 0.6.0 introduced cross-restart compressed thumbnail persistence (#95). This is not directory-list persistence; the cited memory improvement concerned thumbnails.
- `CHANGELOG.md:486-491`: NAS snapshot/recycle/thumbnail subtrees skipped and search capped at two million items. Relevant only to recursive search/index reuse.
- `global_search.rs:131-134` contains a historical inline claim of a 1.4-million-item share taking eight minutes serial versus a little over three with eight workers plus large fetches. No raw run records accompany that comment in the inspected area. It combines two changes and describes a recursive workload, so it cannot predict a flat 7,000-entry listing or this user's NAS.

**Task history**: Searches of `.trellis/tasks/archive` found no prior exact task on the Windows large-fetch listing adapter or persistent immediate-directory caches. The archived Everything task is adjacent search history, not a browsing-cache design; its constraints preserve existing filtering/index behavior (`archive/2026-12/12-02-everything-global-search/prd.md:29-46`). The current Everything spec retains network-share merging through `NetIndex` (`.trellis/spec/arke-app/backend/everything-search.md:109`). Historical line references in archived research were not treated as current source anchors.

**Usable contracts**:

- `CONTRIBUTING.md:42-65`: no slow filesystem/shell/network work on UI thread; no third-party shell extensions loaded into Arke; real user files are not test fixtures; storage paths centralized in `paths.rs`; English code/docs.
- `.trellis/spec/arke-app/backend/settings-json.md:39-66`: settings defaults/forward compatibility/migrations if a setting is eventually selected. No requirement here mandates creating a setting.
- `.trellis/spec/arke-core/backend/index.md:15-21`, core/app database-guidelines, and core quality-guidelines remain templates marked "To fill"; do not present them as detailed cache or enumeration policy.

### Evidence status / remaining measurement boundaries

| Statement | Status |
|---|---|
| Ordinary supported short paths already request large fetches. | Proven by production call. |
| Long patterns and remembered unsupported volumes use std without the hint. | Proven by adapter and installed pinned std source. |
| Every child is separately stat'ed by Entry construction. | Refuted for the Windows adapter and pinned std fallback. |
| Directory custom icons cause enumeration-time server reads. | Not found on this path; folder localized names are a different post-completion worker. |
| NetCache is process-wide shared storage. | Refuted: each DirService constructor has its own cache. |
| Arke has no persistent network state. | Refuted: network search indexes exist; they are not full-fidelity browsing snapshots. |
| Increasing recursive worker count speeds one flat directory. | Not established; workers operate on distinct directories. |
| Any identified candidate explains the reported >=5 seconds. | Unmeasured. |
| Any proposed change provides a quantified speedup. | Unmeasured; no such claim is justified. |

Unknowns necessary to attribute the observed delay include exact path length/verbatim form, whether the provider accepted large fetches, latency in initial FindFirst versus iteration, SMB request/response behavior, local conversion/sort costs, and later decoration/publication/display time. File count alone does not distinguish these. A Windows process restart also does not prove a cold OS/client/server cache.

### External References

No external search or live share measurement performed. The enumeration companion artifact records the locally verified pinned standard-library and Windows binding sources.

### Related Specs

- `.trellis/tasks/12-03-network-share-browsing/prd.md` — current scope, approval boundary and measurement acceptance criteria.
- `.trellis/spec/arke-app/backend/settings-json.md` — possible future settings-format compatibility.
- `.trellis/spec/arke-app/backend/everything-search.md` — existing network index reuse alongside search backends.
- `CONTRIBUTING.md` — executable validation commands and test/storage/threading rules.

## Local Validation Plan Clarifications

Main-agent follow-up after the user clarified numeric type-to-select:

- The primary fixture is at least 7,001 immediate mixed entries with numeric directories `30267`, `30268`, `30272`, and `30276`. Gate initial/partial/final delivery deterministically so keyboard selection can be asserted before the live final snapshot without relying only on wall-clock thresholds.
- The package manifests confirm `arke-core` and the `arke-app` binary target `arke` (`crates/core/Cargo.toml:1-8`; `crates/app/Cargo.toml:1-12`). Use `cargo test -p arke-core -- --test-threads=1` and `cargo test -p arke-app --bin arke -- --test-threads=1` if nextest is unavailable; do not pass `--lib` for the app.
- `.cargo/config.toml:6-9` defines `cargo arke` and `cargo lint` (`clippy --workspace --all-targets -- -D warnings`). Run format/check/focused tests first, then full affected suites. Keep cargo tests/builds sequential to avoid distorting timing-sensitive tests, and preserve the cargo exit code rather than piping to a truncating command.
- Previously recorded environment/global-state failures are only investigation hints, not a waiver: any current failure must be rerun individually and compared with the unchanged baseline before being classified as pre-existing.
- Real native-window validation must exercise blank-list click, numeric typing, highlighted selection/scrolling, refresh, restart and interruption. This is a native GPUI application, not a web page; no browser-only claim substitutes for real desktop validation. Use a disposable profile with `APPDATA` and `LOCALAPPDATA` pointing to test-owned temporary directories, disable folder takeover with the verified guard, and launch `--no-resident` so a test does not attach to the user's live instance. Those CLI flags are parsed in `crates/app/src/main.rs:260-261`, and debug IPC separation is confirmed at `crates/app/src/instance.rs:239`.
- `crates/app/src/tests.rs:2395-2400` supplies the current multi-window test initializer, including `mark_ui_thread` and executor parking. Prefer the existing helper rather than copying incomplete setup.
- The actual user share is read-only verification material, never a fixture directory. Never invoke `--bench list` against it; never create, rename, delete, or synthesize thousands of children there. If real SMB verification is unavailable, disclose that limitation separately from synthetic and local desktop results.

## Caveats / Not Found

- All test claims describe source assertions, **not passing test results from this session**.
- No verified SMB benchmark baseline, new timing run, network syscall trace, cache-persistence simulation, or simultaneous-process test was produced.
- No task history was inspected through git; git operations were prohibited. Changelog and archived task files are the history evidence used.
- The benchmark's ability to create 100,000 entries is an immediate safety caveat for the main agent.
- Main-agent-owned Explorer rendering/`handle_io` and broad service behavior were intentionally excluded.
