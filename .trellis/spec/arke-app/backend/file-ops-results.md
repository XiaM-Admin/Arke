# File-Op Results, Batch Split & Undo Contracts

> How `FileOp` outcomes turn into row accounting, undo entries and search refreshes, using the
> batch rename feature (`RenameMany`) as the worked example. Learned from
> `.trellis/tasks/12-01-batch-rename/`.

## Scenario: `RenameMany` and its part outcomes

### 1. Scope / Trigger

- Trigger: changing `RenameMany` execution (`win_fileops.rs`, `remote_shell.rs`), the failure
  settle, the undo a batch records, or how `handle_op_finished` feeds
  `ExplorerEvent::BatchRenameFinished` and `Explorer::rename_search_hits`.
- Applies to `crates/app/src/win_fileops.rs`, `crates/app/src/explorer_ops.rs`,
  `crates/app/src/explorer.rs`, `crates/app/src/remote_shell.rs`, and the fakes in
  `crates/app/src/tests.rs` (`FakeShell`, `apply_to_fake_fs`).

### 2. Signatures

```rust
// win_fileops.rs
fn settle_rename_result(
    result: Result<OpOutcome, ShellError>,
    failed: Vec<ItemFailure>,
) -> Result<OpOutcome, ShellError>;
fn rename_many_undo(done: Vec<(PathBuf, PathBuf)>, targets: &[(PathBuf, String)]) -> Option<Undo>;

// explorer_ops.rs
type BatchChanges = Vec<(PathBuf, String)>; // (path now, new name)
fn batch_split(changes: &[(PathBuf, String)]) -> (BatchChanges, BatchChanges); // (local, remote)
fn batch_part_result(
    items: &[(PathBuf, String)],
    result: &Result<OpOutcome, ShellError>,
) -> (BatchChanges, BatchChanges); // (renamed, failures as worded lines)
```

### 3. Contracts

- **Phased execution**: `plan_execution` orders rename steps into phases (staging temps
  `__arke_rename_<pid>_<n>__` first when names collide/swaps/chains/parent-child). Each phase is
  its own `IFileOperation`. An aborted phase rolls the staged rows back best effort; any temp
  still standing is appended to `failed` ("kept its temporary name …"), never dropped.
- **Failure surfacing is total**: `settle_rename_result` — empty `failed` returns `result`
  untouched (a plain cancel keeps `Ok(Cancelled)`); `Err(ShellError::Stopped { partial, .. })`
  keeps the variant with the full list; anything else with failures becomes
  `Err(ShellError::Items { failed })`. `Ok(Done)` / `Ok(Cancelled)` never swallow item failures.
  With Arke's own progress (no error UI, `FOF_NOERRORUI`) this end-of-run list is the only report.
- **Undo records finals only**: only rows that reached their final name enter the undo
  (`Undo::PutBack`, `now` = final path → original name). Temporary-name events are not undo
  entries. `undo_with` PutBack runs parents before children, stages temp names for
  ring/chain/case-only swaps, and skips recycle-bin entries (they are never staged).
- **Row accounting**: `batch_part_result` — `Ok(Done)` and `Err(Items | Stopped)` count every
  row the shell did not report (by `is_same_or_inside`) as renamed; a cancel or a whole-op error
  without an item list counts none. Partial batches therefore still report progress.
- **Split order**: the local part runs first, then the remote part, sequentially; one
  `BatchRenameFinished` is emitted after both (`batch_part_done` accumulates). Only the local
  part carries an undo; remote renames never undo (repo-wide behavior — `RemoteShell::touches_remote`
  also makes `FakeShell::file_op_undoable` return none, keeping tests honest).
- **Search refresh**: `handle_op_finished` derives the renamed rows from the op itself; when
  `search_mode` and any row was renamed (partial included), `Explorer::rename_search_hits` patches
  `search_results.hits` + `search_relevance` and pushes the old paths into `search_gone` so the
  walk's late hits under the old path are dropped, like a move's.

### 4. Validation & Error Matrix

| Condition | Result |
| --------- | ------ |
| Every row renamed | `Ok(Done)`; undo holds every row (final → original) |
| Some rows failed | `Err(Items { failed })`; the dialog counts the rest as renamed; undo holds the rows that reached finals |
| Phase aborted | `Err(Stopped { partial, failed })`; rollback leftovers included in `failed` |
| Cancel, nothing failed | `Ok(Cancelled)` kept; "cancelled" notice intact; no row counted renamed |
| Whole-op error without item list | No row counted renamed (conservative) |
| Remote part | Runs after local; no undo anywhere on that path |
| Search mode, partial batch | Hits of renamed rows take new names; old paths land in `search_gone` |
| FakeShell given a remote op | `file_op_undoable` returns no undo (`touches_remote`) |

### 5. Good/Base/Bad Cases

- Good: 5 rows, 1 conflict → `Err(Items[1])`; dialog shows 4 done / 1 failed; Ctrl+Z puts the 4
  back in one step.
- Base: a↔b swap → staging phase then finals; one undo entry holding both PutBacks.
- Bad: returning `Ok(Done)` while `failed` is non-empty (failures vanish and the dialog says all
  rows moved), or treating any non-`Done` result as "nothing renamed" (partial batches lose
  their hit refresh and their row accounting).

### 6. Tests Required

| Test | Assertion point |
| ---- | --------------- |
| `win_fileops::tests::a_batch_rename_reports_every_failure_it_saw` | Empty list passthrough, `Done`/`Cancelled` with failures → `Items`, merge, `Stopped`, list-less error |
| `win_fileops::tests::batch_rename_swap_executes_and_undoes` / `…chain…` / `…case_only…` / `…folder_and_child…` | Staged phases run; one undo; parents restored first |
| `explorer::ops::tests::batch_parts_keep_what_the_shell_renamed` | `Ok(Done)` and partial `Err(Items)` count non-failed rows; cancel/whole error count none |
| `explorer::ops::tests::batch_rename_splits_local_rows_from_server_rows` | Local half first; remote rows detected via `is_remote` |
| `tests_batch_rename::a_batch_of_this_machines_rows_and_a_servers_runs_local_first` | Two ops in order; undo holds only the local rows |
| `tests_batch_rename::find_replace_runs_then_ctrl_z_and_ctrl_y_put_the_name_back_and_on` | `Undo::PutBack` recorded; Ctrl+Y sends the same `RenameMany` again |
| `tests_batch_rename::renamed_search_hits_take_their_new_names_and_drop_the_old_paths` | Hits patched, `search_gone` holds the old path |

### 7. Wrong vs Correct

#### Wrong

```rust
// Failures vanish: the run says everything was renamed and nothing is reported.
let (result, undo) = rename_many_recorded(...); // result = Ok(Done), failed dropped

// Any non-Done counts as "renamed nothing": partial batches lose the refresh and the rows.
let renamed = match result { Ok(OpOutcome::Done) => count_all(), _ => vec![] };
```

#### Correct

```rust
// Fold every failure the run saw into the outcome.
(settle_rename_result(result, failed), rename_many_undo(done, &targets))

// Done and partial outcomes both count the rows the shell did not name as failed.
let renamed = match result {
    Ok(OpOutcome::Done) | Err(ShellError::Items { .. } | ShellError::Stopped { .. }) => rows_minus_failed(items, failed),
    _ => Vec::new(),
};
```

## Conventions from this feature

- **Failures are data, not control flow**: carry them in `ShellError::{Items, Stopped}` and fold
  extra lists in at the end; UI code reads the list, never the variant alone.
- **Undo = finals only**: if a row never reached its final name, it is not undoable; temps are a
  rollback concern, not an undo concern.
- **One finish event per batch**: the split parts accumulate in `batch_part_done`; dialog code
  must not close on the first part.
