# Implementation Plan: Network Directory Keyboard Readiness

## Approval Gate

The user explicitly approved the final planning summary with "开始" on 2026-12-03. Both eight-entry context manifests validated successfully and `task.py start .trellis/tasks/12-03-network-share-browsing` set the task to `in_progress` for the current session. This approval covers implementation and isolated validation, not committing, publishing or modifying the working share.

## Ordered Work

### 1. Capture Baseline and Regression Fixtures

- [x] Load `trellis-before-dev`, current task artifacts and curated context before product edits.
- [x] Record current git status. Only this task directory was untracked; no product edits preceded the baseline. No commit/release/push.
- [x] Record the unchanged baseline: core type-ahead 1/1, `service::tests` filter (including index service) 59/59, app keyboard-navigation 1/1 passed. Untouched test executables saved in `C:/Users/14244/AppData/Local/Temp/arke-network-validation-quwcrj3y` for same-environment regression attribution.
- [x] Added a 7,001-entry mixed FakeFs snapshot fixture and gates for initial/partial/final publication, plus a temporary 7,005-entry native fixture. No files were created in the real share.
- [x] Established the pre-fix failures from original source and research: input dropped before a model exists, no retry on snapshot arrival, old-folder matching during pending navigation, and no durable snapshot on recreation. These were source-level demonstrations; the new regressions were not executed against an untouched executable.
- [ ] Record first useful snapshot, numeric selection and live completion separately. Use existing logging/startup benchmark only where its semantics are sufficient; add narrowly scoped phase timing to existing listing/benchmark code if needed, never a new broad profiling subsystem.

### 2. Preserve Keyboard Intent During Loading

Owned sources: `crates/core/src/typeahead.rs`, `crates/app/src/explorer.rs`, related list input handlers and existing app tests.

- [x] Separated actual-key accumulation from immutable retry; core prefix/cycle and expired-grouping retry tests pass.
- [x] Bound pending selection to generation/path and matched an empty target before the first model; old-folder duplicate-name regression passes.
- [x] Retried accepted cached/partial/final snapshots after content maintenance using existing selection/reveal/scroll behavior.
- [x] Covered success/final/error termination and superseding prefix, navigation, Escape, manual selection and input workflows; successful retry retains the grouped buffer.
- [x] All 14 primary network-browsing GPUI tests and 6 secondary-view regressions pass. They cover 7,001 mixed entries, delayed retry, cache-to-fresh name stability, a reopened disk store, menu/paste/preview/chevron/parent-area cancellation, and secondary cached freshness/Retain/Discard. Full existing regressions remain in the final gate.
- [x] Focused baseline passed before edits; keyboard/cache slices were then implemented concurrently and checked with separate test filters before full-suite validation.

### 3. Implement the Bounded Network Directory Snapshot Store

Owned sources: a focused core cache module and core module exports, `crates/core/src/service.rs`, `crates/app/src/paths.rs`, app shared-service composition and the three DirService construction sites.

- [x] Implemented the DTO, lexical key normalization, size/count limits, memory-only default and disk error-as-miss contract. Entries are reconstructed without runtime collation/display-name state.
- [x] Tested full metadata round-trips, kinds, pre-epoch timestamps, attributes, Unicode names and invalid child names.
- [x] Tested mapped target separation, alias normalization and current hidden rules. Rechecks request a rescan if their mapping changes before/during enumeration rather than diffing or invalidating the old target.
- [x] Tested corrupt/incompatible/oversized records, eviction, unavailable storage, concurrent writers and empty-memory reopening using temporary stores.
- [x] Restored cache before reconnect/live enumeration on the listing worker, preserving cached/incomplete events.
- [x] Captured bounded hidden-inclusive raw entries; failed/cancelled/over-limit captures do not replace complete snapshots.
- [x] Published the live final event before background durable admission/writing; no UI-thread disk I/O or shutdown join.
- [x] Injected one shared production store into primary, tree and column services, with isolated test stores.
- [x] Added terminal iterator-failure handling and prevented truncated rechecks from inferring removals.
- [x] Added explicit Retain/Discard handling, HRESULT missing/access classification and seven translated generic refresh-failure labels; targeted UI tests passed.
- [x] Tested coalesced writes/tombstones, aggregate active-writer budgets and admission-time cancellation for both puts and invalidations.
- [x] Restart/cache-selection, added/removed targets, remapping, interrupted enumeration and cancellation regressions passed. Shared-store construction is source-verified; full-suite multi-pane regressions remain in the final gate.

### 4. Validate the Integrated Experience and Performance

- [x] Ran format/check, focused regressions, complete core/app suites, strict core all-target lint, strict app production lint and isolated native build. Full-suite/lint baseline failures and isolated reruns are recorded below; no warnings were suppressed.
- [x] Launched the final native GPUI executable with disposable APPDATA/LOCALAPPDATA, `ARKE_NO_FOLDER_HANDLER=1`, `--ppid-relaunched` and `--no-resident`. Used an explicit temporary linker output to avoid overwriting the user's running debug executable.
- [x] Native 7,005-entry fixture: clicked in the file list, typed `30272`, verified selected/offscreen=false UIA and visible highlight, moved to `30276`, retained that selection through F5, cleared with Escape, navigated parent/back, closed/reopened, and selected `30272` again. Screenshots were opened and inspected. Blank-area and delayed-snapshot interruption are covered by GPUI tests.
- [x] Covered cold/no-cache, in-memory revisit, empty-memory disk hit after restart, stale/offline labeling and remapped-drive identity with gated FakeFs/service tests. The synthetic delayed backend proves pre-completion ordering; the native window exercised only the local fixture.
- [x] Checked drive mappings read-only: `Y:` is not mapped in this session. Real-SMB throughput/restart verification is unavailable; do not claim a measured network speedup. Existing debug/release Arke processes are left untouched. Native UI validation will use a copied executable, isolated profile and a temporary 7,005-entry local fixture.
- [ ] Compare complete-list timing and local-directory behavior against the baseline; report first-useful-selection gains separately from final enumeration. Broader Win32/SMB throughput changes require evidence and a reviewed plan amendment rather than speculative work in this slice.
- [x] Completed independent core/UI checks plus final inline verification across cache validation, failure/cancellation races, operation follow-ups and all three listing consumers. Corrected findings and reran focused/full regressions; final test-only lint corrections passed the 38-test network filter again.

### 5. Finish Without Automatic Publication

- [x] Updated existing core error-handling and app quality specs (and indexes) with executable directory/cache and deferred-input contracts; no unrelated spec expansion.
- [x] Implementation work is verified. Recorded the unchanged test/lint baseline failures and missing real-share timing; the Trellis task and final integration task remain in progress rather than claiming A7 complete.
- [x] Presented changed behavior, validation evidence and the live-network measurement limitation. No commit, archive, tag, release or push was performed or authorized.

## Verification Results — 2026-12-03

### Automated checks

| Check | Untouched baseline | Candidate |
| --- | --- | --- |
| Core complete suite | 553 passed, 3 failed, 10 ignored | 587 passed, same 3 failed, 10 ignored |
| App complete suite | 1,759 passed, 12 failed, 42 ignored | Final rerun: 1,779 passed, same 12 failed, 42 ignored |
| Network cache tests | Not present | 25 passed |
| Service filter (includes index service) | 59 passed | 67 passed |
| TypeAhead tests | 1 passed | 2 passed |
| App network filter | Existing tests only | 38 passed, 1 network-dependent ignored |
| Format/check/native build | Focused baseline captured | Passed |
| Strict core all-target and app production clippy | — | Passed |
| Combined strict all-target clippy | Unchanged test source | Only `tests_tabs.rs:3878`, existing 104/100-line function warning remains |

There are 54 new tests: 34 core and 20 GPUI. The final network filter passed again after the last test-only borrow/semicolon lint fixes. No warning suppression or unrelated test rewrite was added.

The first complete app candidate run had one additional timeout in `tests::menu_parts::a_command_in_a_packaged_submenu_shows_on_its_own`. Its exact test and all 19 menu-parts tests passed in separate baseline and candidate processes. A second complete candidate run did not reproduce it and had exact failure-name parity with the untouched baseline. The existing test uses a shell wait without pumping UI work; no unrelated menu-test change was made.

All baseline failures were also rerun in separate baseline/candidate processes. In both versions, core format/order tests passed independently and the DNS expectation still failed; 10 of the 12 app failures passed independently, while Chinese name ordering and the DNS expectation remained identical failures. `cargo-nextest` is unavailable. These checks do not claim an all-green full-suite gate.

### Native evidence and measurement boundary

- Final production code was linked to a temporary executable, avoiding locked user debug binaries. Test-owned windows only were launched/closed; the real user profile and existing app instances were left untouched.
- UIA and inspected screenshots confirmed `30272` selected and visible in the 7,005-entry local fixture before and after closing/reopening. Down selected `30276`; F5 preserved it; Escape cleared selection; parent/back navigation worked.
- Durable network-cache restoration before live completion is proven by gated service/GPUI tests using a recreated store with empty memory, not by the local-folder native test.
- One warm local debug-build F5 sample after builds/tests finished logged 7,005 entries, 5.2 ms enumeration, 3.9 ms final sort, 0.2 ms open and 0.0 ms partial-snapshot work. This is a candidate-only diagnostic, not a before/after comparison or an SMB speedup claim.
- The real `Y:` mapping is absent. R2/A7 before/after network timings and cold SMB throughput remain unverified; the task stays `in_progress` for that measurement/acceptance. Pre-fix keyboard failures were established from source, not executed through the newly added tests on the untouched executable.

Evidence root: `C:/Users/14244/AppData/Local/Temp/arke-network-validation-quwcrj3y`.

- Full logs: `baseline-core-full.log`, `baseline-app-full.log`, `candidate-core-full.log`, `candidate-app-full.log`, `candidate-app-full-rerun.log`.
- Isolated comparisons: `core-isolated-comparison.log`, `app-isolated-comparison.log`, `menu-isolated-comparison.log`.
- Final native screenshots: `native-final-selected.png`, `native-final-restarted.png`; runtime phase log: `native-runtime-174629.log`.

No commit, push, release, archive, dependency/configuration/permission change or real-share write was performed.

## Validation Commands

Use the actual package/bin targets; the app has no library target. First run baseline filters that already exist, then the new focused module/test filters.

```bash
cargo test -p arke-core typeahead::tests -- --test-threads=1
cargo test -p arke-core service::tests -- --test-threads=1
cargo test -p arke-app --bin arke keyboard_navigation_typeahead_and_history -- --test-threads=1
cargo fmt --all -- --check
cargo check -p arke-core -p arke-app
cargo test -p arke-core -- --test-threads=1
cargo test -p arke-app --bin arke -- --test-threads=1
cargo clippy -p arke-core -p arke-app --all-targets -- -D warnings
cargo build -p arke-app --bin arke
```

Use nextest when installed if its isolation is needed; otherwise investigate suspect libtest failures individually and compare against the unchanged baseline. Do not treat historical environment failures as automatically excused. Preserve command exit codes and complete logs; do not pipe test commands into output truncation.

## Safety and Rollback Boundaries

- Never run `arke <working-share> --bench list`: it calls `fill` and creates entries up to 100,000. Never manufacture fixtures in the user's `Y:` working directory, modify SMB settings, or create a network share without separate permission.
- Runtime tests use isolated temporary profiles. No restore-over-user-profile operation should be needed; do not kill unrelated Arke processes.
- Existing `RealFs::read_dir` stays authoritative. No recursive-search/backend, registration, release, dependency or permission changes are required.
- Cache files live only in a versioned rebuildable local directory. Unknown/malformed files are misses; product rollback can ignore the new directory/format. Never wipe unrelated cache/profile data.
- Keyboard and cache work are separate review slices. If one fails, retain the last verified slice and revise only task-owned changes; no destructive git reset/restore or broad stashing.
- If design assumptions change materially during implementation, return to planning and review the revised artifacts before proceeding.
