# Workspace Modals Tied to a Tab

> Executable contracts for dialogs the workspace opens over a pane, using the batch rename
> dialog as the template. Learned from `.trellis/tasks/12-01-batch-rename/`: gating close while
> an async submit runs is only safe together with a tie to the source tab.

## Scenario: batch rename dialog (`BatchRenameSlot`)

### 1. Scope / Trigger

- Trigger: a modal's finish event routes through a source `Entity<Explorer>`, and/or close is
  gated while an async submit is in flight. Any new tab-scoped modal needs the same two pieces.
- Applies to `crates/app/src/workspace.rs` (`open_batch_rename`, slot structs),
  `crates/app/src/batch_rename.rs` (`close_if_idle`, `finished`), and
  `crates/app/src/text_input.rs` (multi-line paste hook).
- Siblings with the same shape: `ArchivePasswordSlot`, `NetDialogSlot`.

### 2. Signatures

```rust
// workspace.rs — the slot keeps the dialog and BOTH subscriptions.
struct BatchRenameSlot {
    dialog: Entity<batch_rename::BatchRenameDialog>,
    _events: Subscription, // dialog -> workspace: Submit / Closed
    _source: Subscription, // source explorer release -> slot cleared
}

// batch_rename.rs
fn close_if_idle(&mut self, cx: &mut Context<Self>); // emits Closed only while !submitting
fn finished(&mut self, renamed, failures, close_on_done: bool, cx); // clears submitting first

// text_input.rs
type MultilinePasteHook = Box<dyn FnMut(&str, &mut Context<TextInput>) -> Option<String>>;
fn set_multiline_paste(&mut self, hook: MultilinePasteHook);
```

### 3. Contracts

- **One dialog per window**: the open path returns early while the slot is occupied; a second
  `ExplorerEvent::BatchRename` must not replace a live dialog (both would submit into the one
  `batch_pending` slot on the explorer).
- **Source-tab tie (required whenever close is gated)**: on open, register
  `cx.observe_release(source_explorer, …)` and keep the `Subscription` in the slot; the callback
  sets the slot to `None`. Why: `BatchRenameFinished` is emitted through the source explorer's
  own event loop. Close the tab mid-run (Ctrl+W is bound at the Workspace context, which the
  modal sits in) and the explorer drops, the report never comes, `submitting` stays true — with
  close gated the dialog would never be dismissible and a new batch could never open.
- **Close gating**: Esc, the veil and the header X all route through `close_if_idle`, which
  returns while `submitting`. `finished()` clears `submitting` first, closes on clean +
  `close_on_done`, and keeps the dialog open but closable on failures (banner + failed rows).
- **Submit rendezvous**: the dialog emits `Submit { changes, close_on_done }`; the workspace
  weakens the source and calls `explorer.run_batch_rename`. If the source is already gone, the
  slot is cleared (nothing is left to report to).
- **Focus**: restored to the active pane only on `Closed`.
- **Stay-open reloads siblings**: on Apply (`close_on_done == false`) `finished()` rebuilds the
  `Siblings` snapshot and reloads the folders, so round two validates against the names the
  first round left behind (a vacated name is free again; a stale snapshot would false-conflict).
- **Multi-line paste hook**: with a hook installed and clipboard text containing CR/LF, the hook
  returns `Some(line)` for this field and the field replaces its whole content (select-all) —
  still one undo step. Text without CR/LF, and every field without a hook, keeps the old
  behavior: newlines flattened to spaces, inserted at the caret. Only the batch dialog's manual
  name fields install the hook.

### 4. Validation & Error Matrix

| Condition | Result |
| --------- | ------ |
| Esc / veil / X while `submitting` | Inert; the run's outcome decides (clean+close → close, failures → stays open, closable) |
| Source tab closed while the dialog is idle | Slot cleared by the release observer; no dead dialog left |
| Source tab closed mid-run | Slot cleared at once; the op finishes with no receiver (`tx.send` fails silently), no panic |
| Source gone before Submit | Submit clears the slot instead of running the batch |
| Second Execute during a run | No-op: `gate()` disables the buttons and `batch_pending` holds one batch |
| Apply (stay open) | Sibling snapshot rebuilt; actions re-enabled once every folder reloaded |
| Paste with hook, multi-line text | Field gets its line as the whole name; rows below take theirs |
| Paste with hook, single-line text | Not hooked: flattened, inserted at the caret |

### 5. Good/Base/Bad Cases

- Good: a batch runs, the user presses Ctrl+W — tab and dialog go together; when the parked op
  finishes nothing panics and the slot is free.
- Base: a batch with failures stays open with the failing rows marked; Esc then closes it.
- Bad: gating close on `submitting` without a source-tab tie — a tab closed mid-run produces a
  permanently unclosable modal (the pre-fix state this spec exists for).

### 6. Tests Required

| Test | Assertion point |
| ---- | --------------- |
| `tests_batch_rename::a_batch_in_flight_keeps_the_dialog_and_takes_no_second_batch` | Esc/X/veil inert while submitting; second submit sends nothing; idle Esc closes |
| `tests_batch_rename::closing_the_source_tab_takes_a_running_dialog_with_it` | Slot cleared after the tab closes; op ending with no receiver panics nothing (fails without the observer) |
| `tests_batch_rename::apply_keeps_the_dialog_open_with_the_new_names` | A vacated name is free in round two — the snapshot was reloaded |
| `tests_batch_rename::a_multiline_paste_in_a_manual_field_replaces_that_rows_whole_name` | Real Ctrl+V replaces the whole name; the next row takes its line |
| `text_input::tests::a_paste_is_its_own_undo_step` | Hooked select-all + replace is still one undo step |
| `tests_batch_rename::wait_open` gate helpers | Buttons stay disabled until every folder's names are in |

### 7. Wrong vs Correct

#### Wrong

```rust
// Close gated on submit, but nothing ties the dialog to the tab it reports through:
// Ctrl+W mid-run drops the explorer, nothing ever clears `submitting`, Esc stays inert.
let sub = cx.subscribe_in(&dialog, window, move |this, _, event, window, cx| { /* … */ });
self.batch_rename = Some((dialog, sub));

// Hooked paste that inserts at the caret turns a whole name into a name plus a line.
if hooked { let range = self.selected_range; /* … insert at caret … */ }
```

#### Correct

```rust
let release = cx.observe_release(source, |this, _, cx| {
    this.batch_rename = None;
    cx.notify();
});
let sub = cx.subscribe_in(&dialog, window, move |this, _, event, window, cx| { /* … */ });
self.batch_rename = Some(BatchRenameSlot { dialog, _events: sub, _source: release });

// The hook fills whole names: select all, then one replacement.
if hooked {
    self.selected_range = 0..self.content.len();
}
```

## Conventions from this feature

- **Gated close ⇒ release observer**: any modal that refuses to close while work runs must also
  observe its source entity's release. The two arrive as a pair; review them together.
- **Threaded results ⇒ slot identity check**: when a dialog's submit starts background work, the
  answer may land after Esc closed the dialog. Apply it only if the slot still holds the same
  dialog entity id (see `workspace.rs::on_shelf_lock`, the `shelf_lock` slot, and
  `shelf-lock.md`); otherwise a cancelled unlock would still fire.
- **One slot, one batch**: single-flight guards live in the open path (`is_some()` early return)
  and in the dialog's `gate()`; do not add a second queue.
- **Test hooks** are `#[cfg(test)] pub(crate)` methods on the dialog (e.g. `submit_action`,
  `set_find_rule`, `manual_field_for_test`) so integration tests drive the same private paths
  the buttons use, not a parallel copy.
