# Improve Large Network Share Directory Browsing

## Goal

Make large shared directories usable for keyboard type-to-select before live enumeration finishes: type a numeric folder name in the focused file list, locate/select it as soon as its entry is available, and avoid retyping when it arrives later. Preserve the last complete directory contents across application restarts so repeat visits do not wait for the network before becoming useful.

## Background and Decisions

- The user reports at least five seconds to read more than 7,000 files/folders on another local-network device. The working parent is `Y:\(勿删)DRILL\A2-DRILL\NEW-yizuan`, with numeric children such as `30267`, `30268`, `30272`, and `30276`; UNC and mapped-network-drive access must both be covered.
- The user clicks the blank area of the file list and types digits to select a folder. "Find" does not mean the search box or recursive search; the reported problem is that loading prevents the intended selection until enumeration completes.
- On 2026-12-03 the user accepted showing previously cached contents after restart with an explicit refreshing state, followed by live reconciliation. Temporary missing new entries or retained deleted entries are acceptable while refreshing.
- Task creation and this freshness policy were approved during planning. The user approved the final implementation summary with "开始" on 2026-12-03; the task is active. No settings, permissions, or shared-folder changes are authorized.

## Confirmed Repository Evidence

| Finding | Evidence |
| --- | --- |
| Slow listings already send partial sorted snapshots at a nominal 200 ms interval after entries arrive; blocked network calls can delay the first batch. Each partial clones/sorts accumulated entries. | `crates/core/src/service.rs:521-556` |
| The current directory cache is memory-only, up to 32 directory keys and 50,000 visible entries per admitted listing. It is created per DirService/Explorer pane, not shared process-wide. | `crates/core/src/service.rs:139-184,200-213`; `crates/app/src/explorer.rs:1529-1537` |
| A revisit sends an incomplete cached snapshot, suppresses shrinking fresh partial lists, then publishes the final live list. | `crates/core/src/service.rs:400-425,532-586` |
| Cached-refreshing/offline labels and filtering of cached/incomplete entries already exist. | `crates/app/src/explorer_view.rs:935-966`; `crates/app/locales/app.yml:7814-7829`; `crates/app/src/explorer.rs:2968-3030` |
| Network directories have watches plus request/focus-driven rechecks up to 10,000 entries, with no periodic polling. | `crates/core/src/service.rs:505-513,636-739` |
| Recursive search and persistent global network indexes are separate from the immediate-directory view. | `crates/app/src/explorer.rs:3168-3199`; `crates/app/src/global_search.rs:749-803` |
| Keyboard matching runs only on key events against the current view, drops input before a view exists, and is not retried when a snapshot arrives. During pending navigation the view can still belong to the old folder. | `crates/app/src/explorer.rs:2940-2955,4355-4415,2407-2463,2716-2722` |
| The 1,000 ms type-ahead timeout groups successive input; increasing it alone would not add later-snapshot matching. | `crates/core/src/typeahead.rs:14-46` |
| The ordinary Windows adapter already uses basic find data with LARGE_FETCH and constructs entries from enumeration records without per-child stat calls. No runtime evidence attributes the reported five seconds to a specific layer. | `crates/core/src/winfs.rs:859-877,1017-1059`; `research/windows-enumeration-adapter.md` |
| The existing headless listing benchmark populates its target to 100,000 entries and is unsafe on a real working directory. | `crates/app/src/bench_list.rs:94-105,136-166`; `research/validation-harness-and-history.md` |

## Requirements

- **R1 — Early numeric selection:** When a cached or partial view contains the target, ordinary list-focused numeric type-to-select selects and reveals the matching row without waiting for live completion. Preserve existing prefix, case, repeat-character cycle, and one-second input grouping behavior; do not require the search box.
- **R2 — Measured performance:** Distinguish first usable listing/selection, initial enumeration wait, iteration/snapshot work, final sorting, and complete live display. Establish before/after timings and examine cold-load costs without assuming a per-entry network bottleneck. Do not promise an unmeasured fixed speedup or replace the enumeration API speculatively.
- **R3 — Restart cache:** Persist the last successfully completed immediate-directory contents locally for reuse after restart and across newly opened panes. Display them as previous contents while background live refresh runs; preserve the full-list cache view until a successful fresh listing replaces it. Data from failed, cancelled, or truncated enumeration must not overwrite the last complete snapshot.
- **R4 — Correctness and resource limits:** Preserve navigation, sorting, hidden-item rules, filtering, explicit refresh, watching, offline/login behavior and filesystem-operation correctness. Keep cache storage bounded, local to the current user and rebuildable. A mapped drive reassigned to another share must not reuse the previous share's entries. Cache reads/writes must not block the UI or corrupt each other across processes. Cached metadata is not proof of file existence or authorization.
- **R5 — Scope and approval:** Limit implementation to the converged directory-browsing/keyboard workflow, its cache integration and validation. Review this PRD, technical design and implementation plan before task activation.
- **R6 — Input survives loading:** Preserve an unmatched type-to-select intent for the requested folder while its entries are loading. Retry on relevant entry arrival without retyping or inventing a new keystroke. Bind it to that navigation, never match the old folder, and stop when it succeeds, loading ends without a match/fails, or a newer user action supersedes it. Later data must not steal a selection after mouse/arrow/Escape/navigation or another input workflow.

## In Scope

- Immediate-directory browsing over UNC paths and mapped network drives, including the user's numeric-folder workflow.
- Cached and cold/no-cache loading, restart reuse, background live replacement, bounded local persistence and failure handling.
- Regression coverage for local folders, existing filtering, numeric/non-numeric prefix matching, expanded/grouped views and all directory-service consumers.
- Safe synthetic/native-desktop verification and read-only real-share measurement when available.

## Out of Scope

- Recursive subfolder/content search, full-PC index redesign, server/NAS configuration, a new background service or database.
- Changing ordinary type-to-select into exact-path probing on every key, inventing rows not returned by cache/enumeration, or automatically opening a folder instead of selecting it.
- New cache settings UI, registry/permission changes, package upgrades, release/commit/push, or writes to the user's working share.
- Speculative replacement of the existing Win32 enumeration backend; broader cold-throughput changes require measured evidence and a separately reviewed plan amendment.

## Acceptance Criteria

- [x] **A1 (R1, R3):** With more than 7,000 mixed entries and uniquely matching numeric folders including `30272`, focus the file list and type `30272`; a cached/partial target is selected and scrolled into view before a deliberately delayed final live listing. No search-box input is used.
- [x] **A2 (R6):** Type before the first matching-generation snapshot, or before the target appears in a later cold/no-cache partial batch; its publication triggers selection without retyping, even after the input-grouping interval passes. On a cache hit, a new target absent from that cache becomes eligible when the final fresh snapshot is published, because existing cache-hit partial suppression is retained. An old folder with the same name is never selected for pending new-folder navigation.
- [x] **A3 (R4, R6):** A later manual selection, arrow/mouse action, Escape, new input workflow/prefix, navigation or tab teardown prevents the old pending intent from moving selection. Successful selection or final no-match/failure ends retry.
- [x] **A4 (R3):** After complete enumeration and a flushed cache write, recreate the service/application with the same isolated cache directory; previous entries are usable for selection before delayed network completion and are visibly marked as refreshing. This does not mean persisting an unfinished keyboard sequence across process exit.
- [x] **A5 (R3, R4):** Successful live refresh adds/removes/updates entries, clears the cached indicator and agrees with the source listing; retained selections follow names rather than unstable row indexes. Missing cached selections are removed after verified completion.
- [x] **A6 (R4):** UNC/mapped aliases and remapped drives use the intended target identity; current hidden-item rules and sort settings apply after restart. Corrupt, oversized, wrong-version/wrong-key caches are misses. Offline, access-denied, interrupted and failed enumerations never become authoritative empty/complete snapshots.
- [ ] **A7 (R2, R4):** Capture reproducible before/after first-useful, numeric-selection and final-live timings, plus cold-phase diagnostics, without writing test data into the real share. Cache persistence adds no synchronous disk work to UI handling or the live-final publication path; complete listing and local-folder regressions are checked separately.
- [x] **A8 (R4, R5):** Core and GPUI tests, native-window keyboard/scroll/restart checks and quality gates are completed or their environment limitations explicitly reported. Existing sorting/filtering/refresh/file operations and rapid navigation remain correct. No product code is implemented before final approval.

## Risks and Deferred Measurements

- The five-second delay is user-reported; no benchmark or live network trace has been collected. The throughput share among SMB, initial FindFirst, iteration, snapshot sorting and rendering is deferred to the implementation baseline, not assumed to be solved by caching.
- With no prior cache, an entry cannot be selected before it is returned by the server. The guarantee is early selection when available and no forced retyping, not immediate discovery of a never-seen target.
- A cache necessarily contains previous names/metadata on the local machine and may be stale or unavailable; current live access and filesystem operations remain authoritative.
- Existing search indexes have different fidelity/freshness semantics and are not a substitute for full directory snapshots. Existing raw enumeration, cancellation and watch contracts must remain intact.

## Planning Artifacts

- `design.md`: architecture, cache format/lifetime/identity, pending-input state and integration contracts.
- `implement.md`: ordered execution and validation plan, safety boundaries and rollback points.
- `implement.jsonl` / `check.jsonl`: curated spec/research context.
- `research/listing-ui-and-freshness.md`, `research/type-to-select-during-loading.md`, `research/windows-enumeration-adapter.md`, `research/cache-storage-and-injection.md`, `research/validation-harness-and-history.md`: verified evidence and measurement limitations.
