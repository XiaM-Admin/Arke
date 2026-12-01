//! Batch rename dialog: four rule pages (find/replace, insert, numbering, manual) over a list of
//! entries, with a live preview of every new name and the buttons that hand the changes to the
//! explorer. The rules themselves live in `arke_core::batch_rename`; this module is the UI.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::Fs;
use arke_core::batch_rename::{
    self, CaseTransform, Edits, EvalContext, FindReplaceConfig, FindReplaceRule, InsertConfig,
    InsertContent, InsertPosition, MetadataField, NumberSpec, NumberStyle, NumberingConfig,
    Preview, PreviewRow, RenameItem, RenameMode, RenameRule, RenameSort, RowStatus, Siblings,
};
use arke_core::filetype::kind_for_extension;
use arke_core::remote::is_remote;
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, Role, SharedString, Subscription, UniformListScrollHandle, Window,
    div, prelude::*, svg, uniform_list,
};
use rust_i18n::t;

use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::explorer::{kind_icon, spawn_thread};
use crate::shell::{PickRequest, PickTarget, Shell};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{self, UiFont as _};

/// What the dialog tells the workspace.
pub(crate) enum BatchRenameEvent {
    /// Rename these rows: `(source path, final file name)` per changed row.
    Submit {
        /// The rows to rename, in list order.
        changes: Vec<(PathBuf, String)>,
        /// Whether the dialog should go away once the renames are done.
        close_on_done: bool,
    },
    /// The user closed the dialog (the `x` or Esc).
    Closed,
}

/// The modality of one rename: a self-contained entity that owns its rules, its preview and the
/// sibling names it checks against.
pub(crate) struct BatchRenameDialog {
    fs: Arc<dyn Fs>,
    shell: Arc<dyn Shell>,
    /// The rows, in the order they arrived.
    items: Vec<RenameItem>,
    /// Row ids in display order: the one source of truth for what the list shows.
    order: Vec<u64>,
    mode: RenameMode,
    find_replace: FindReplaceConfig,
    insert: InsertConfig,
    numbering: NumberingConfig,
    edits: Edits,
    sort: RenameSort,
    siblings: Siblings,
    /// Folders whose sibling names are still loading; the buttons wait for them.
    pending: HashSet<PathBuf>,
    /// Folders whose sibling names are in [`BatchRenameDialog::siblings`].
    loaded: HashSet<PathBuf>,
    /// A rename is running: both buttons stay disabled until [`BatchRenameDialog::finished`].
    submitting: bool,
    banner: Option<String>,
    /// Why a row failed, keyed by the path the rename was tried at.
    failures: HashMap<PathBuf, String>,
    /// The manual page's per-row fields, keyed by [`RenameItem::id`] and kept between frames so
    /// typing and focus survive a redraw.
    manual_inputs: HashMap<u64, Entity<TextInput>>,
    /// The row whose manual field has the user's attention; a multi-line paste starts there.
    manual_focus: Option<u64>,
    /// The find/replace rows' fields, one pair per rule, in rule order.
    rule_inputs: Vec<(Entity<TextInput>, Entity<TextInput>)>,
    /// The other rule fields (text, numbers), keyed by a name of their own.
    inputs: HashMap<&'static str, Entity<TextInput>>,
    /// Ids for rows added from the picker: never a counterpart of an entry the explorer sent.
    next_id: u64,
    focus: FocusHandle,
    list_scroll: UniformListScrollHandle,
    /// Kept alive so the fields keep reporting their changes.
    subs: Vec<Subscription>,
}

impl EventEmitter<BatchRenameEvent> for BatchRenameDialog {}

impl Focusable for BatchRenameDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BatchRenameDialog {
    /// Opens on `items`, which arrive in display order.
    pub(crate) fn new(
        items: Vec<RenameItem>,
        fs: Arc<dyn Fs>,
        shell: Arc<dyn Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let order = items.iter().map(|item| item.id).collect();
        let next_id = items.iter().map(|item| item.id).max().unwrap_or(0) + 1;
        let mut this = Self {
            fs,
            shell,
            items,
            order,
            mode: RenameMode::FindReplace,
            find_replace: FindReplaceConfig {
                rules: vec![FindReplaceRule {
                    find: String::new(),
                    replace: String::new(),
                    use_regex: false,
                    case_sensitive: false,
                }],
                include_extension: false,
                case_transform: CaseTransform::None,
            },
            insert: default_insert(),
            numbering: NumberingConfig::default(),
            edits: Edits::new(),
            sort: RenameSort::Initial,
            siblings: Siblings::new(),
            pending: HashSet::new(),
            loaded: HashSet::new(),
            submitting: false,
            banner: None,
            failures: HashMap::new(),
            manual_inputs: HashMap::new(),
            manual_focus: None,
            rule_inputs: Vec::new(),
            inputs: HashMap::new(),
            next_id,
            focus,
            list_scroll: UniformListScrollHandle::new(),
            subs: Vec::new(),
        };
        this.load_siblings(cx);
        this
    }

    // ───────────────────────── Rules and preview ─────────────────────────

    /// The rule of the active page.
    fn rule(&self) -> RenameRule {
        match self.mode {
            RenameMode::FindReplace => RenameRule::FindReplace(self.find_replace.clone()),
            RenameMode::Insert => RenameRule::Insert(self.insert.clone()),
            RenameMode::Numbering => RenameRule::Numbering(self.numbering.clone()),
            RenameMode::Manual => RenameRule::Manual,
        }
    }

    /// The machine's current UTC offset, for the date fields.
    fn eval_context() -> EvalContext {
        EvalContext {
            utc_offset: i32::try_from(crate::win::clock().utc_offset).unwrap_or(0),
        }
    }

    fn item(&self, id: u64) -> Option<&RenameItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The rows in the order the rules see them (numbering and pasting follow it).
    fn ordered(&self) -> Vec<RenameItem> {
        let mut items: Vec<RenameItem> = self
            .order
            .iter()
            .filter_map(|id| self.item(*id).cloned())
            .collect();
        batch_rename::sort_items(&mut items, self.sort);
        items
    }

    /// The rows in list order and what the active rule makes of them.
    fn evaluate(&self) -> (Vec<RenameItem>, Preview) {
        let items = self.ordered();
        let preview = batch_rename::preview(
            &items,
            &self.rule(),
            &self.edits,
            &self.siblings,
            &Self::eval_context(),
        );
        (items, preview)
    }

    /// Whether the two action buttons may run: nothing loading, nothing in flight and every row
    /// either changed or left alone (no invalid name, no conflict, no broken rule).
    fn gate(&self, preview: &Preview) -> bool {
        self.pending.is_empty()
            && !self.submitting
            && preview.error_count() == 0
            && preview.changed_count() > 0
    }

    /// Whether any row lives on a server, where the picker cannot go.
    fn any_remote(&self) -> bool {
        self.items.iter().any(|item| is_remote(&item.path))
    }

    // ───────────────────────── Sibling names ─────────────────────────

    /// Lists every folder the rows live in, for the conflict checks.
    fn load_siblings(&mut self, cx: &mut Context<Self>) {
        let mut folders: Vec<PathBuf> = Vec::new();
        for item in &self.items {
            let Some(parent) = item.path.parent() else {
                continue;
            };
            let parent = arke_core::path::normalize(parent);
            if self.loaded.contains(&parent) || self.pending.contains(&parent) {
                continue;
            }
            folders.push(parent);
        }
        for folder in folders {
            self.pending.insert(folder.clone());
            let fs = Arc::clone(&self.fs);
            let (tx, rx) = flume::bounded(1);
            let dir = folder.clone();
            spawn_thread("batch-rename-siblings", move || {
                let names: Vec<String> = match fs.read_dir(&dir) {
                    Ok(listed) => listed
                        .filter_map(|entry| entry.ok().map(|entry| entry.name.to_string()))
                        .collect(),
                    Err(_) => Vec::new(),
                };
                let _ = tx.send(names);
            });
            cx.spawn(async move |this, cx| {
                if let Ok(names) = rx.recv_async().await {
                    let _ = this.update(cx, |this, cx| this.siblings_loaded(&folder, names, cx));
                }
            })
            .detach();
        }
    }

    fn siblings_loaded(&mut self, folder: &Path, names: Vec<String>, cx: &mut Context<Self>) {
        self.siblings.add_folder(folder, names);
        self.pending.remove(folder);
        self.loaded.insert(folder.to_path_buf());
        cx.notify();
    }

    // ───────────────────────── Rows ─────────────────────────

    fn remove_row(&mut self, id: u64, cx: &mut Context<Self>) {
        self.order.retain(|other| *other != id);
        self.items.retain(|item| item.id != id);
        self.edits.remove(id);
        self.manual_inputs.remove(&id);
        if self.manual_focus == Some(id) {
            self.manual_focus = None;
        }
        cx.notify();
    }

    fn set_mode(&mut self, mode: RenameMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        cx.notify();
    }

    fn set_sort(&mut self, sort: RenameSort, cx: &mut Context<Self>) {
        if self.sort == sort {
            return;
        }
        self.sort = sort;
        cx.notify();
    }

    fn add_rule(&mut self, cx: &mut Context<Self>) {
        self.find_replace.rules.push(FindReplaceRule {
            find: String::new(),
            replace: String::new(),
            use_regex: false,
            case_sensitive: false,
        });
        cx.notify();
    }

    fn remove_rule(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.find_replace.rules.len() <= 1 {
            return;
        }
        self.find_replace.rules.remove(index);
        // The fields follow the rule indices; start them over from the remaining rules.
        self.rule_inputs.clear();
        cx.notify();
    }

    /// Drops every rule (and every manual name), back to the state the dialog opened in.
    fn reset_rules(&mut self, cx: &mut Context<Self>) {
        self.find_replace = FindReplaceConfig {
            rules: vec![FindReplaceRule {
                find: String::new(),
                replace: String::new(),
                use_regex: false,
                case_sensitive: false,
            }],
            include_extension: false,
            case_transform: CaseTransform::None,
        };
        self.insert = default_insert();
        self.numbering = NumberingConfig::default();
        self.edits.clear();
        self.rule_inputs.clear();
        self.inputs.clear();
        self.manual_inputs.clear();
        self.manual_focus = None;
        self.banner = None;
        self.failures.clear();
        cx.notify();
    }

    // ───────────────────────── Fields ─────────────────────────

    /// A one-line field that writes what is typed back through `on_change`.
    fn text_field(
        &mut self,
        initial: &str,
        placeholder: String,
        cx: &mut Context<Self>,
        on_change: impl Fn(&mut Self, String) + 'static,
    ) -> Entity<TextInput> {
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        input.update(cx, |input, cx| input.set_text(initial.to_owned(), cx));
        let sub = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                on_change(this, input.read(cx).text().to_owned());
                cx.notify();
            }
        });
        self.subs.push(sub);
        input
    }

    /// One of the named rule fields, made on first use and kept afterwards.
    fn named_input(
        &mut self,
        key: &'static str,
        initial: &str,
        placeholder: String,
        cx: &mut Context<Self>,
        on_change: impl Fn(&mut Self, String) + 'static,
    ) -> Entity<TextInput> {
        if let Some(input) = self.inputs.get(key).cloned() {
            return input;
        }
        let input = self.text_field(initial, placeholder, cx, on_change);
        self.inputs.insert(key, input.clone());
        input
    }

    /// The find and replace fields of rule `index`, made (with the earlier ones) on first use.
    fn rule_inputs(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> (Entity<TextInput>, Entity<TextInput>) {
        while self.rule_inputs.len() <= index {
            let ix = self.rule_inputs.len();
            let (find, replace) = self.find_replace.rules.get(ix).map_or_else(
                || (String::new(), String::new()),
                |rule| (rule.find.clone(), rule.replace.clone()),
            );
            let find_input = self.text_field(
                &find,
                t!("batch_rename.opt.find").into_owned(),
                cx,
                move |this, text| {
                    if let Some(rule) = this.find_replace.rules.get_mut(ix) {
                        rule.find = text;
                    }
                },
            );
            let replace_input = self.text_field(
                &replace,
                t!("batch_rename.opt.replace").into_owned(),
                cx,
                move |this, text| {
                    if let Some(rule) = this.find_replace.rules.get_mut(ix) {
                        rule.replace = text;
                    }
                },
            );
            self.rule_inputs.push((find_input, replace_input));
        }
        self.rule_inputs[index].clone()
    }

    /// The manual field of one row, made on first use and kept so its focus survives a redraw.
    fn manual_input(&mut self, id: u64, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some(input) = self.manual_inputs.get(&id).cloned() {
            return input;
        }
        let name = self
            .item(id)
            .map_or_else(String::new, |item| item.name.clone());
        let current = self.edits.get(id).map_or(name, str::to_owned);
        let input = cx.new(|cx| TextInput::new("", cx));
        input.update(cx, |input, cx| input.set_text(current, cx));
        Self::attach_manual_paste(&input, id, cx);
        let sub = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                this.edits.insert(id, input.read(cx).text().to_owned());
                cx.notify();
            }
        });
        self.subs.push(sub);
        self.manual_inputs.insert(id, input.clone());
        input
    }

    /// Routes a multi-line paste in one row's field through the core's whole-name filling.
    fn attach_manual_paste(input: &Entity<TextInput>, id: u64, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        input.update(cx, |input, _| {
            input.set_multiline_paste(Box::new(move |text: &str, cx: &mut Context<TextInput>| {
                let dialog = this.upgrade()?;
                dialog.update(cx, |dialog, cx| dialog.paste_rows(id, text, cx))
            }));
        });
    }

    /// Fills the rows from `start` down with the clipboard's lines; returns the line the pasting
    /// row takes, so its field shows it.
    fn paste_rows(&mut self, id: u64, text: &str, cx: &mut Context<Self>) -> Option<String> {
        let items = self.ordered();
        let start = items.iter().position(|item| item.id == id)?;
        let lines = batch_rename::paste_lines(text);
        let filled = batch_rename::apply_multiline_paste(&items, &mut self.edits, start, text);
        if filled == 0 {
            return None;
        }
        // The rows below the focused one show the names the paste gave them; the focused row's own
        // field takes the line through the usual replace path.
        let rest = items.iter().skip(start + 1).take(filled.saturating_sub(1));
        for item in rest {
            let name = self
                .edits
                .get(item.id)
                .map_or_else(|| item.name.clone(), str::to_owned);
            if let Some(input) = self.manual_inputs.get(&item.id).cloned() {
                input.update(cx, |input, cx| input.set_text(name, cx));
            }
        }
        lines.first().cloned()
    }

    // ───────────────────────── Adding items ─────────────────────────

    /// Appends rows the picker brought back, skipping paths already in the batch.
    fn add_items(&mut self, mut items: Vec<RenameItem>, cx: &mut Context<Self>) {
        let mut known: HashSet<PathBuf> = self
            .items
            .iter()
            .map(|item| lower_path(&item.path))
            .collect();
        for item in items.drain(..) {
            if !known.insert(lower_path(&item.path)) {
                continue;
            }
            self.order.push(item.id);
            self.items.push(item);
        }
        self.load_siblings(cx);
        cx.notify();
    }

    /// Adds the picked paths: folders contribute their direct children, files themselves.
    fn picked(&mut self, paths: Vec<PathBuf>, folders: bool, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let fs = Arc::clone(&self.fs);
        let base = self.next_id;
        let (tx, rx) = flume::bounded(1);
        spawn_thread("batch-rename-picked", move || {
            let mut items = Vec::new();
            for (offset, path) in paths.into_iter().enumerate() {
                let mut id = base + u64::try_from(offset).unwrap_or(0);
                if folders {
                    let listed = fs.read_dir(&path).map(Iterator::collect::<Vec<_>>);
                    for entry in listed.unwrap_or_default().into_iter().flatten() {
                        let is_dir = matches!(entry.kind, arke_core::EntryKind::Dir);
                        items.push(RenameItem {
                            id,
                            path: path.join(&*entry.name),
                            name: entry.name.to_string(),
                            is_dir,
                            size: entry.size,
                            modified: entry.modified,
                            created: entry.created,
                        });
                        id = id.wrapping_add(1_000_000);
                    }
                } else {
                    let stat = fs.stat(&path).ok();
                    items.push(RenameItem {
                        id,
                        name: path
                            .file_name()
                            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                        path: path.clone(),
                        is_dir: false,
                        size: stat.as_ref().map_or(0, |entry| entry.size),
                        modified: stat.as_ref().and_then(|entry| entry.modified),
                        created: stat.as_ref().and_then(|entry| entry.created),
                    });
                }
            }
            let _ = tx.send(items);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(items) = rx.recv_async().await {
                let count = items.len();
                let _ = this.update(cx, |this, cx| {
                    this.next_id = this
                        .next_id
                        .saturating_add(u64::try_from(count).unwrap_or(0) + 1_000_000);
                    this.add_items(items, cx);
                });
            }
        })
        .detach();
    }

    /// Asks Windows for files or folders on a background thread.
    fn browse(&mut self, folders: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.any_remote() {
            return;
        }
        let request = PickRequest {
            title: if folders {
                t!("batch_rename.action.add_folders").into_owned()
            } else {
                t!("batch_rename.action.add_files").into_owned()
            },
            filter_name: t!("batch_rename.filter_all_files").into_owned(),
            patterns: "*.*".to_owned(),
            folder: self
                .items
                .first()
                .and_then(|item| item.path.parent())
                .map(Path::to_path_buf),
            target: if folders {
                PickTarget::Folders
            } else {
                PickTarget::MultiFiles
            },
        };
        let shell = Arc::clone(&self.shell);
        let owner = crate::explorer::Explorer::owner_from(window);
        let (tx, rx) = flume::bounded(1);
        spawn_thread("batch-rename-pick", move || {
            let _ = tx.send(shell.pick_file(&request, owner));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(paths)) = rx.recv_async().await {
                let _ = this.update(cx, |this, cx| this.picked(paths, folders, cx));
            }
        })
        .detach();
    }

    // ───────────────────────── Submit and finish ─────────────────────────

    /// Hands the changed rows to the workspace; does nothing while a button is disabled.
    fn submit(&mut self, close_on_done: bool, cx: &mut Context<Self>) {
        let (items, preview) = self.evaluate();
        if !self.gate(&preview) {
            return;
        }
        let changes = preview.renames(&items);
        if changes.is_empty() {
            return;
        }
        self.submitting = true;
        self.banner = None;
        self.failures.clear();
        cx.emit(BatchRenameEvent::Submit {
            changes,
            close_on_done,
        });
        cx.notify();
    }

    /// The dialog goes away, unless a batch is in flight: the workspace would clear its slot and
    /// a reopened dialog could send a second batch while the first one still holds the single
    /// batch slot, so the first finish would land in the wrong one.
    fn close_if_idle(&mut self, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        cx.emit(BatchRenameEvent::Closed);
    }

    /// The renames are over: `renamed` succeeded, `failures` carry an already localized reason.
    /// With nothing failed the dialog closes (when the run asked for it) or shows the new names;
    /// otherwise it stays open with the failing rows marked.
    pub(crate) fn finished(
        &mut self,
        renamed: Vec<(PathBuf, String)>,
        failures: Vec<(PathBuf, String)>,
        close_on_done: bool,
        cx: &mut Context<Self>,
    ) {
        self.submitting = false;
        for (path, name) in renamed {
            let Some(item) = self.items.iter_mut().find(|item| item.path == path) else {
                continue;
            };
            item.path = path.with_file_name(&name);
            item.name.clone_from(&name);
            let id = item.id;
            self.edits.remove(id);
            if let Some(input) = self.manual_inputs.get(&id).cloned() {
                input.update(cx, |input, cx| input.set_text(name.clone(), cx));
            }
        }
        if failures.is_empty() {
            self.failures.clear();
            self.banner = None;
            if close_on_done {
                cx.emit(BatchRenameEvent::Closed);
                return;
            }
        } else {
            self.banner = Some(
                failures
                    .iter()
                    .map(|(_, text)| text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            for (path, text) in failures {
                self.failures.insert(path, text);
            }
        }
        // The folders no longer hold the names they did: read them again, so the next round
        // checks against the names as they are now (a name this batch vacated is free again).
        // The buttons wait for the reads, as they do when the dialog opens.
        self.siblings = Siblings::new();
        self.loaded.clear();
        self.load_siblings(cx);
        cx.notify();
    }

    // ───────────────────────── What the tests look at ─────────────────────────

    /// The preview rows, in the order the list shows them.
    #[cfg(test)]
    pub(crate) fn preview_rows(&self) -> Vec<PreviewRow> {
        self.evaluate().1.rows
    }

    /// The row ids in the order the list shows them.
    #[cfg(test)]
    #[allow(
        dead_code,
        reason = "the batch rename's window tests read the list order with it"
    )]
    pub(crate) fn display_order(&self) -> Vec<u64> {
        self.evaluate().0.iter().map(|item| item.id).collect()
    }

    /// Whether the two action buttons are live right now.
    #[cfg(test)]
    pub(crate) fn execute_enabled(&self) -> bool {
        let (_, preview) = self.evaluate();
        self.gate(&preview)
    }

    /// The changes a press of Execute would send.
    #[cfg(test)]
    pub(crate) fn changes(&self) -> Vec<(PathBuf, String)> {
        let (items, preview) = self.evaluate();
        preview.renames(&items)
    }

    /// Whether every folder's sibling names arrived: the buttons wait for them.
    #[cfg(test)]
    pub(crate) fn siblings_ready(&self) -> bool {
        self.pending.is_empty()
    }

    /// The page a tab click shows, so a test reaches the manual page's names.
    #[cfg(test)]
    pub(crate) fn switch_mode(&mut self, mode: RenameMode, cx: &mut Context<Self>) {
        self.set_mode(mode, cx);
    }

    /// The one find/replace rule the fields would hold, typed at once.
    #[cfg(test)]
    pub(crate) fn set_find_rule(
        &mut self,
        find: &str,
        replace: &str,
        case_sensitive: bool,
        use_regex: bool,
        cx: &mut Context<Self>,
    ) {
        self.find_replace.rules = vec![FindReplaceRule {
            find: find.to_owned(),
            replace: replace.to_owned(),
            use_regex,
            case_sensitive,
        }];
        cx.notify();
    }

    /// The names the manual page's fields would hold, typed at once.
    #[cfg(test)]
    pub(crate) fn set_manual_edits(&mut self, pairs: &[(u64, String)], cx: &mut Context<Self>) {
        self.edits.clear();
        for (id, name) in pairs {
            self.edits.insert(*id, name.clone());
        }
        cx.notify();
    }

    /// A press of one of the action buttons.
    #[cfg(test)]
    pub(crate) fn submit_action(&mut self, close_on_done: bool, cx: &mut Context<Self>) {
        self.submit(close_on_done, cx);
    }

    /// A multi-line paste in the field of row `id`, returning the line that row takes.
    #[cfg(test)]
    pub(crate) fn paste_into_row(
        &mut self,
        id: u64,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.paste_rows(id, text, cx)
    }

    /// The manual page's field for row `id`, once the page has drawn it: the window tests paste
    /// into it through the real [`TextInput`] path.
    #[cfg(test)]
    pub(crate) fn manual_field_for_test(&self, id: u64) -> Option<Entity<TextInput>> {
        self.manual_inputs.get(&id).cloned()
    }

    // ───────────────────────── Drawing ─────────────────────────

    /// Whether the rows live in more than one folder, so each shows where it is.
    fn spans_folders(items: &[RenameItem]) -> bool {
        let mut folders: HashSet<&Path> = HashSet::new();
        for item in items {
            folders.insert(item.path.parent().unwrap_or_else(|| Path::new("")));
        }
        folders.len() > 1
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one row of the preview, painted part by part"
    )]
    fn preview_row(
        &mut self,
        items: &[RenameItem],
        rows: &[PreviewRow],
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let item = items.get(index)?.clone();
        let row = rows.get(index)?.clone();
        let spanned = Self::spans_folders(items);
        let status_color = status_color(row.status);
        let extension = batch_rename::split_name(&item.name, item.is_dir)
            .1
            .trim_start_matches('.');
        let kind = if item.is_dir {
            arke_core::filetype::FileKind::Folder
        } else {
            kind_for_extension(extension)
        };
        let id = item.id;
        let failure = self.failures.get(&item.path).cloned();
        let error = failure.or_else(|| status_text(row.status));
        let new_name: AnyElement = if self.mode == RenameMode::Manual {
            let input = self.manual_input(id, cx);
            field_box(input).into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(status_color)
                .child(row.new_name)
                .into_any_element()
        };
        let parent_label: Option<String> = spanned
            .then(|| {
                item.path
                    .parent()
                    .map_or_else(String::new, |parent| parent.display().to_string())
            })
            .filter(|text| !text.is_empty());
        Some(
            div()
                .id(("batch-rename-row", index))
                .w_full()
                .min_h(theme::h_row())
                .px(theme::s_8())
                .py(theme::s_4())
                .flex()
                .items_center()
                .gap(theme::s_8())
                .border_b_1()
                .border_color(theme::line())
                .when(self.manual_focus == Some(id), |d| d.bg(theme::wash()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.manual_focus = Some(id);
                        cx.notify();
                    }),
                )
                .child(kind_icon(kind, theme::icon()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_color(theme::text())
                                .child(item.name.clone()),
                        )
                        .when_some(parent_label, |d, parent| {
                            d.child(
                                div()
                                    .truncate()
                                    .text_size(theme::fs_11())
                                    .text_color(theme::text_subtle())
                                    .child(parent),
                            )
                        }),
                )
                .child(
                    div()
                        .size(theme::s_8())
                        .flex_none()
                        .rounded(theme::R_FULL)
                        .bg(status_color),
                )
                .child(new_name)
                .child(
                    icon_button(
                        ("batch-rename-remove", index),
                        Icon::Close,
                        t!("batch_rename.action.remove").into_owned(),
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_row(id, cx)),
                    )
                    .into_any_element(),
                )
                .when_some(error, |d, text| {
                    d.child(
                        div()
                            .max_w(theme::scaled_px(220.))
                            .text_size(theme::fs_11())
                            .text_color(theme::danger())
                            .child(text),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (items, preview) = self.evaluate();
        range
            .filter_map(|index| self.preview_row(&items, &preview.rows, index, cx))
            .collect()
    }
}

/// `/a/b` -> `/a/b` lowercased, for comparing paths the way Windows does.
fn lower_path(path: &Path) -> PathBuf {
    PathBuf::from(path.as_os_str().to_string_lossy().to_lowercase())
}

const fn default_insert() -> InsertConfig {
    InsertConfig {
        content: InsertContent::Text(String::new()),
        position: InsertPosition::Start,
    }
}

fn status_color(status: RowStatus) -> gpui::Rgba {
    if status.is_changed() {
        theme::signal()
    } else if status.is_error() {
        theme::danger()
    } else {
        theme::text_subtle()
    }
}

/// What is wrong with a row, already localized; `None` for a row that is fine.
fn status_text(status: RowStatus) -> Option<String> {
    match status {
        RowStatus::Unchanged | RowStatus::Changed => None,
        RowStatus::InvalidName(error) => Some(error.to_string()),
        RowStatus::ConflictDuplicateBatch => Some(t!("batch_rename.status.duplicate").into_owned()),
        RowStatus::ConflictExisting => Some(t!("batch_rename.status.existing").into_owned()),
        RowStatus::RegexError => Some(t!("batch_rename.status.regex").into_owned()),
    }
}

// ───────────────────────── Small elements ─────────────────────────

/// A text field's frame: the border and padding the raw input doesn't draw.
fn field_box(input: Entity<TextInput>) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .items_center()
        .rounded(theme::r_8())
        .border_1()
        .border_color(theme::line())
        .bg(theme::wash())
        .child(input)
}

/// A pill that reads as pressed when `on`.
fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = label.into();
    div()
        .id(id)
        .a11y_toggle(label.clone(), on)
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(theme::r_8())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .when(on, |d| {
            d.bg(theme::signal_wash())
                .text_color(theme::signal())
                .font_weight(theme::FW_STRONG)
        })
        .when(!on, |d| {
            d.bg(theme::wash())
                .text_color(theme::text_muted())
                .hover(|s| s.bg(theme::wash_strong()))
        })
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

/// The little label that names a group of chips or a field.
fn caption(text: impl Into<SharedString>) -> AnyElement {
    div()
        .flex_none()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(text.into())
        .into_any_element()
}

fn icon_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let label = label.into();
    div()
        .id(id)
        .a11y_button(label)
        .size(theme::s_24())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(theme::r_4())
        .cursor_pointer()
        .hover(|s| s.bg(theme::wash_strong()))
        .on_click(on_click)
        .child(
            svg()
                .path(icon.path())
                .size(theme::icon())
                .text_color(theme::text_muted()),
        )
}

fn text_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = label.into();
    div()
        .id(id)
        .a11y_button(label.clone())
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(theme::r_8())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .bg(theme::wash())
        .text_color(theme::text())
        .hover(|s| s.bg(theme::wash_strong()))
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

/// The dialog's action button; `primary` fills it with the accent colour.
fn action_button(
    id: &'static str,
    label: impl Into<SharedString>,
    enabled: bool,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = label.into();
    div()
        .id(id)
        .a11y_button(label.clone())
        .a11y_disabled(!enabled)
        .h(theme::h_ctl())
        .px(theme::s_16())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(theme::r_8())
        .cursor_pointer()
        .when(enabled && primary, |d| {
            d.bg(theme::signal())
                .text_color(theme::on_signal())
                .hover(|s| s.bg(theme::signal_line()))
        })
        .when(enabled && !primary, |d| {
            d.bg(theme::wash())
                .text_color(theme::text())
                .border_1()
                .border_color(theme::line())
                .hover(|s| s.bg(theme::wash_strong()))
        })
        .when(!enabled, |d| {
            d.bg(theme::wash())
                .text_color(theme::text_disabled())
                .opacity(0.6)
        })
        .when(enabled, |d| d.on_click(on_click))
        .child(label)
        .into_any_element()
}

// ───────────────────────── The rule pages ─────────────────────────

impl BatchRenameDialog {
    fn render_tabs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tabs = [
            (
                RenameMode::FindReplace,
                t!("batch_rename.tab.find_replace").into_owned(),
            ),
            (
                RenameMode::Insert,
                t!("batch_rename.tab.insert").into_owned(),
            ),
            (
                RenameMode::Numbering,
                t!("batch_rename.tab.numbering").into_owned(),
            ),
            (
                RenameMode::Manual,
                t!("batch_rename.tab.manual").into_owned(),
            ),
        ];
        div()
            .w_full()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_4())
            .children(tabs.into_iter().enumerate().map(|(index, (mode, label))| {
                chip(
                    ("batch-rename-tab", index),
                    label,
                    self.mode == mode,
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.set_mode(mode, cx)),
                )
            }))
            .into_any_element()
    }

    fn render_rules(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = match self.mode {
            RenameMode::FindReplace => self.render_find_replace(cx),
            RenameMode::Insert => self.render_insert(cx),
            RenameMode::Numbering => self.render_numbering(cx),
            RenameMode::Manual => Self::render_manual(cx),
        };
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(body)
            .into_any_element()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one tab's controls, in reading order"
    )]
    fn render_find_replace(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.find_replace.rules.len();
        let mut rows: Vec<AnyElement> = Vec::with_capacity(count);
        for index in 0..count {
            let (find_input, replace_input) = self.rule_inputs(index, cx);
            let rule = self.find_replace.rules.get(index);
            let case_sensitive = rule.is_some_and(|rule| rule.case_sensitive);
            let use_regex = rule.is_some_and(|rule| rule.use_regex);
            let removals = count > 1;
            rows.push(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .child(field_box(find_input))
                    .child(field_box(replace_input))
                    .child(chip(
                        ("batch-rename-rule-case", index),
                        t!("batch_rename.opt.case_sensitive").into_owned(),
                        case_sensitive,
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(rule) = this.find_replace.rules.get_mut(index) {
                                rule.case_sensitive = !rule.case_sensitive;
                            }
                            cx.notify();
                        }),
                    ))
                    .child(chip(
                        ("batch-rename-rule-regex", index),
                        t!("batch_rename.opt.use_regex").into_owned(),
                        use_regex,
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(rule) = this.find_replace.rules.get_mut(index) {
                                rule.use_regex = !rule.use_regex;
                            }
                            cx.notify();
                        }),
                    ))
                    .when(removals, |d| {
                        d.child(
                            icon_button(
                                ("batch-rename-rule-remove", index),
                                Icon::Close,
                                t!("batch_rename.opt.remove_rule").into_owned(),
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.remove_rule(index, cx);
                                }),
                            )
                            .into_any_element(),
                        )
                    })
                    .into_any_element(),
            );
        }
        let extension = self.find_replace.include_extension;
        let transform = self.find_replace.case_transform;
        let transforms = [
            (
                CaseTransform::None,
                t!("batch_rename.opt.case_none").into_owned(),
            ),
            (
                CaseTransform::Lowercase,
                t!("batch_rename.opt.case_lower").into_owned(),
            ),
            (
                CaseTransform::Uppercase,
                t!("batch_rename.opt.case_upper").into_owned(),
            ),
            (
                CaseTransform::TitleCase,
                t!("batch_rename.opt.case_title").into_owned(),
            ),
        ];
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .children(rows)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(theme::s_8())
                    .child(chip(
                        "batch-rename-extension",
                        t!("batch_rename.opt.include_extension").into_owned(),
                        extension,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.find_replace.include_extension =
                                !this.find_replace.include_extension;
                            cx.notify();
                        }),
                    ))
                    .child(caption(t!("batch_rename.opt.case_transform").into_owned()))
                    .children(
                        transforms
                            .into_iter()
                            .enumerate()
                            .map(|(index, (choice, label))| {
                                chip(
                                    ("batch-rename-case", index),
                                    label,
                                    transform == choice,
                                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.find_replace.case_transform = choice;
                                        cx.notify();
                                    }),
                                )
                            }),
                    )
                    .child(text_button(
                        "batch-rename-add-rule",
                        t!("batch_rename.opt.add_rule").into_owned(),
                        cx.listener(|this, _: &ClickEvent, _, cx| this.add_rule(cx)),
                    )),
            )
            .into_any_element()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one tab's controls, in reading order"
    )]
    fn render_insert(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let content = self.insert.content.clone();
        let position = self.insert.position;
        let contents = [
            (
                InsertContent::Text(String::new()),
                t!("batch_rename.opt.content_text").into_owned(),
            ),
            (
                InsertContent::Sequence(NumberSpec::default()),
                t!("batch_rename.opt.content_sequence").into_owned(),
            ),
            (
                InsertContent::Metadata(MetadataField::ModifiedDate),
                t!("batch_rename.opt.content_metadata").into_owned(),
            ),
        ];
        let content_index = match content {
            InsertContent::Text(_) => 0,
            InsertContent::Sequence(_) => 1,
            InsertContent::Metadata(_) => 2,
        };
        let positions = [
            (
                InsertPosition::Start,
                t!("batch_rename.opt.position_start").into_owned(),
            ),
            (
                position_at(position),
                t!("batch_rename.opt.position_at").into_owned(),
            ),
            (
                position_end(position),
                t!("batch_rename.opt.position_end").into_owned(),
            ),
        ];
        let position_index = match position {
            InsertPosition::Start => 0,
            InsertPosition::At { .. } => 1,
            InsertPosition::End { .. } => 2,
        };
        let mut params: Vec<AnyElement> = Vec::new();
        match &content {
            InsertContent::Text(text) => {
                let text = text.clone();
                let input = self.named_input(
                    "insert.text",
                    &text,
                    t!("batch_rename.opt.content_text").into_owned(),
                    cx,
                    |this, typed| {
                        if let InsertContent::Text(text) = &mut this.insert.content {
                            *text = typed;
                        }
                    },
                );
                params.push(caption(t!("batch_rename.opt.content_text").into_owned()));
                params.push(field_box(input).into_any_element());
            }
            InsertContent::Sequence(spec) => {
                let spec = *spec;
                params.extend(self.number_fields(
                    "batch-rename-insert-style",
                    ["insert.start", "insert.step", "insert.width"],
                    spec,
                    cx,
                    |this, spec| {
                        if let InsertContent::Sequence(current) = &mut this.insert.content {
                            *current = spec;
                        }
                    },
                ));
            }
            InsertContent::Metadata(field) => {
                let field = *field;
                let fields = [
                    (
                        MetadataField::ModifiedDate,
                        t!("batch_rename.opt.field_modified_date").into_owned(),
                    ),
                    (
                        MetadataField::ModifiedDateTime,
                        t!("batch_rename.opt.field_modified_datetime").into_owned(),
                    ),
                    (
                        MetadataField::CreatedDate,
                        t!("batch_rename.opt.field_created_date").into_owned(),
                    ),
                    (
                        MetadataField::ParentFolder,
                        t!("batch_rename.opt.field_parent_folder").into_owned(),
                    ),
                    (
                        MetadataField::Extension,
                        t!("batch_rename.opt.field_extension").into_owned(),
                    ),
                ];
                params.push(caption(t!("batch_rename.opt.field").into_owned()));
                params.extend(
                    fields
                        .into_iter()
                        .enumerate()
                        .map(|(index, (choice, label))| {
                            chip(
                                ("batch-rename-field", index),
                                label,
                                field == choice,
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.insert.content = InsertContent::Metadata(choice);
                                    cx.notify();
                                }),
                            )
                        }),
                );
            }
        }
        let mut extras: Vec<AnyElement> = Vec::new();
        match position {
            InsertPosition::At { after, from_end } => {
                let input = self.named_input(
                    "insert.after",
                    &after.to_string(),
                    t!("batch_rename.opt.after").into_owned(),
                    cx,
                    |this, typed| {
                        if let InsertPosition::At { after, .. } = &mut this.insert.position {
                            *after = typed.trim().parse().unwrap_or(0);
                        }
                    },
                );
                extras.push(caption(t!("batch_rename.opt.after").into_owned()));
                extras.push(field_box(input).into_any_element());
                extras.push(chip(
                    "batch-rename-from-end",
                    t!("batch_rename.opt.from_end").into_owned(),
                    from_end,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let InsertPosition::At { from_end, .. } = &mut this.insert.position {
                            *from_end = !*from_end;
                        }
                        cx.notify();
                    }),
                ));
            }
            InsertPosition::End { include_extension } => {
                extras.push(chip(
                    "batch-rename-insert-extension",
                    t!("batch_rename.opt.include_extension").into_owned(),
                    include_extension,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let InsertPosition::End { include_extension } = &mut this.insert.position
                        {
                            *include_extension = !*include_extension;
                        }
                        cx.notify();
                    }),
                ));
            }
            InsertPosition::Start => {}
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme::s_8())
                    .child(caption(t!("batch_rename.opt.content").into_owned()))
                    .children(
                        contents
                            .into_iter()
                            .enumerate()
                            .map(|(index, (choice, label))| {
                                chip(
                                    ("batch-rename-content", index),
                                    label,
                                    content_index == index,
                                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.set_insert_content(choice.clone(), cx);
                                    }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme::s_8())
                    .children(params),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme::s_8())
                    .child(caption(t!("batch_rename.opt.position").into_owned()))
                    .children(
                        positions
                            .into_iter()
                            .enumerate()
                            .map(|(index, (choice, label))| {
                                chip(
                                    ("batch-rename-position", index),
                                    label,
                                    position_index == index,
                                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.set_insert_position(choice, cx);
                                    }),
                                )
                            }),
                    )
                    .children(extras),
            )
            .into_any_element()
    }

    /// The Insert page's content chip: pressing the one already showing keeps what it holds (the
    /// text typed, the numbers set), and changing the kind drops the old kind's fields so they are
    /// built again from the model.
    fn set_insert_content(&mut self, choice: InsertContent, cx: &mut Context<Self>) {
        if same_content_kind(&self.insert.content, &choice) {
            return;
        }
        self.insert.content = choice;
        self.inputs.remove("insert.text");
        self.inputs.remove("insert.start");
        self.inputs.remove("insert.step");
        self.inputs.remove("insert.width");
        cx.notify();
    }

    /// The Insert page's position chip, which keeps the count and direction a position already
    /// had; a change of kind drops the number field so it shows the model's value again.
    fn set_insert_position(&mut self, choice: InsertPosition, cx: &mut Context<Self>) {
        if same_position_kind(self.insert.position, choice) {
            return;
        }
        self.insert.position = choice;
        self.inputs.remove("insert.after");
        cx.notify();
    }

    fn render_numbering(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let config = self.numbering.clone();
        let prefix = self.named_input(
            "number.prefix",
            &config.prefix,
            t!("batch_rename.opt.prefix").into_owned(),
            cx,
            |this, typed| this.numbering.prefix = typed,
        );
        let suffix = self.named_input(
            "number.suffix",
            &config.suffix,
            t!("batch_rename.opt.suffix").into_owned(),
            cx,
            |this, typed| this.numbering.suffix = typed,
        );
        let numbers = self.number_fields(
            "batch-rename-number-style",
            ["number.start", "number.step", "number.width"],
            config.number,
            cx,
            |this, spec| {
                this.numbering.number = spec;
            },
        );
        div()
            .w_full()
            .flex()
            .items_end()
            .gap(theme::s_8())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .child(caption(t!("batch_rename.opt.prefix").into_owned()))
                    .child(field_box(prefix)),
            )
            .child(div().flex().flex_col().gap(theme::s_4()).children(numbers))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .child(caption(t!("batch_rename.opt.suffix").into_owned()))
                    .child(field_box(suffix)),
            )
            .into_any_element()
    }

    /// Start, step, width and the four number styles, written back through `set`. `tag` and `keys`
    /// keep the Insert and Numbering pages' fields apart.
    #[allow(
        clippy::too_many_lines,
        reason = "the shared number controls, in reading order"
    )]
    fn number_fields(
        &mut self,
        tag: &'static str,
        keys: [&'static str; 3],
        spec: NumberSpec,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Self, NumberSpec) + Clone + 'static,
    ) -> Vec<AnyElement> {
        let start = spec.start;
        let step = spec.step;
        let width = spec.width;
        let style = spec.style;
        let set_start = set.clone();
        let start_input = self.named_input(
            keys[0],
            &start.to_string(),
            t!("batch_rename.opt.start").into_owned(),
            cx,
            move |this, typed| {
                let mut next = spec;
                next.start = typed.trim().parse().unwrap_or(0);
                set_start(this, next);
            },
        );
        let set_step = set.clone();
        let step_input = self.named_input(
            keys[1],
            &step.to_string(),
            t!("batch_rename.opt.step").into_owned(),
            cx,
            move |this, typed| {
                let mut next = spec;
                next.step = typed.trim().parse().unwrap_or(1).max(1);
                set_step(this, next);
            },
        );
        let set_width = set.clone();
        let width_input = self.named_input(
            keys[2],
            &width.to_string(),
            t!("batch_rename.opt.width").into_owned(),
            cx,
            move |this, typed| {
                let mut next = spec;
                next.width = typed.trim().parse().unwrap_or(0);
                set_width(this, next);
            },
        );
        let styles = [
            (
                NumberStyle::Arabic,
                t!("batch_rename.opt.style_arabic").into_owned(),
            ),
            (
                NumberStyle::LowerAlpha,
                t!("batch_rename.opt.style_lower").into_owned(),
            ),
            (
                NumberStyle::UpperAlpha,
                t!("batch_rename.opt.style_upper").into_owned(),
            ),
            (
                NumberStyle::ChineseLower,
                t!("batch_rename.opt.style_chinese").into_owned(),
            ),
        ];
        let labelled = |label: String, input: Entity<TextInput>| {
            div()
                .flex_none()
                .w(theme::scaled_px(72.))
                .flex()
                .flex_col()
                .gap(theme::s_4())
                .child(caption(label))
                .child(field_box(input))
                .into_any_element()
        };
        vec![
            div()
                .flex()
                .items_end()
                .gap(theme::s_8())
                .child(labelled(
                    t!("batch_rename.opt.start").into_owned(),
                    start_input,
                ))
                .child(labelled(
                    t!("batch_rename.opt.step").into_owned(),
                    step_input,
                ))
                .child(labelled(
                    t!("batch_rename.opt.width").into_owned(),
                    width_input,
                ))
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(theme::s_4())
                .child(caption(t!("batch_rename.opt.style").into_owned()))
                .children(
                    styles
                        .into_iter()
                        .enumerate()
                        .map(|(index, (choice, label))| {
                            let set = set.clone();
                            chip(
                                (tag, index),
                                label,
                                style == choice,
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    let mut next = spec;
                                    next.style = choice;
                                    set(this, next);
                                    cx.notify();
                                }),
                            )
                        }),
                )
                .into_any_element(),
        ]
    }

    fn render_manual(cx: &mut Context<Self>) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(t!("batch_rename.manual_hint").into_owned()),
            )
            .child(text_button(
                "batch-rename-manual-reset",
                t!("batch_rename.manual_reset").into_owned(),
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    batch_rename::reset_all(&mut this.edits);
                    for (id, input) in this.manual_inputs.clone() {
                        let name = this
                            .item(id)
                            .map_or_else(String::new, |item| item.name.clone());
                        input.update(cx, |input, cx| input.set_text(name, cx));
                    }
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the footer's controls and stats, in reading order"
    )]
    fn render_footer(
        &mut self,
        selected: usize,
        changed: usize,
        conflicts: usize,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let remote = self.any_remote();
        let sorts = [
            (
                RenameSort::Initial,
                t!("batch_rename.sort.initial").into_owned(),
            ),
            (
                RenameSort::NameAsc,
                t!("batch_rename.sort.name_asc").into_owned(),
            ),
            (
                RenameSort::NameDesc,
                t!("batch_rename.sort.name_desc").into_owned(),
            ),
            (
                RenameSort::ModifiedAsc,
                t!("batch_rename.sort.modified_asc").into_owned(),
            ),
            (
                RenameSort::ModifiedDesc,
                t!("batch_rename.sort.modified_desc").into_owned(),
            ),
            (
                RenameSort::SizeAsc,
                t!("batch_rename.sort.size_asc").into_owned(),
            ),
            (
                RenameSort::SizeDesc,
                t!("batch_rename.sort.size_desc").into_owned(),
            ),
        ];
        let sort = self.sort;
        let add_note = remote.then(|| t!("batch_rename.notice.remote").into_owned());
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(theme::s_8())
                    .child(if remote {
                        div()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_subtle())
                            .child(add_note.unwrap_or_default())
                            .into_any_element()
                    } else {
                        text_button(
                            "batch-rename-add-folders",
                            t!("batch_rename.action.add_folders").into_owned(),
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.browse(true, window, cx);
                            }),
                        )
                    })
                    .when(!remote, |d| {
                        d.child(text_button(
                            "batch-rename-add-files",
                            t!("batch_rename.action.add_files").into_owned(),
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.browse(false, window, cx);
                            }),
                        ))
                    })
                    .child(text_button(
                        "batch-rename-reset",
                        t!("batch_rename.action.reset").into_owned(),
                        cx.listener(|this, _: &ClickEvent, _, cx| this.reset_rules(cx)),
                    ))
                    .child(caption(t!("batch_rename.sort.label").into_owned()))
                    .children(
                        sorts
                            .into_iter()
                            .enumerate()
                            .map(|(index, (choice, label))| {
                                chip(
                                    ("batch-rename-sort", index),
                                    label,
                                    sort == choice,
                                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.set_sort(choice, cx);
                                    }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s_8())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_muted())
                            .child(
                                t!(
                                    "batch_rename.stats",
                                    selected = selected,
                                    changed = changed,
                                    conflicts = conflicts
                                )
                                .into_owned(),
                            ),
                    )
                    .child(action_button(
                        "batch-rename-apply",
                        t!("batch_rename.action.apply").into_owned(),
                        enabled,
                        false,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.submit(false, cx)),
                    ))
                    .child(action_button(
                        "batch-rename-execute",
                        t!("batch_rename.action.execute").into_owned(),
                        enabled,
                        true,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.submit(true, cx)),
                    )),
            )
            .into_any_element()
    }
}

/// Whether two Insert page contents are the same kind (text, number or file information),
/// whatever each of them holds.
const fn same_content_kind(current: &InsertContent, choice: &InsertContent) -> bool {
    matches!(
        (current, choice),
        (InsertContent::Text(_), InsertContent::Text(_))
            | (InsertContent::Sequence(_), InsertContent::Sequence(_))
            | (InsertContent::Metadata(_), InsertContent::Metadata(_))
    )
}

/// Whether two Insert page positions are the same kind (start, after a count, or the end).
const fn same_position_kind(current: InsertPosition, choice: InsertPosition) -> bool {
    matches!(
        (current, choice),
        (InsertPosition::Start, InsertPosition::Start)
            | (InsertPosition::At { .. }, InsertPosition::At { .. })
            | (InsertPosition::End { .. }, InsertPosition::End { .. })
    )
}

/// The Insert page's `At` position, keeping the count and the direction it already had.
const fn position_at(position: InsertPosition) -> InsertPosition {
    match position {
        InsertPosition::At { after, from_end } => InsertPosition::At { after, from_end },
        _ => InsertPosition::At {
            after: 0,
            from_end: false,
        },
    }
}

/// The Insert page's `End` position, keeping its extension choice.
const fn position_end(position: InsertPosition) -> InsertPosition {
    match position {
        InsertPosition::End { include_extension } => InsertPosition::End { include_extension },
        _ => InsertPosition::End {
            include_extension: false,
        },
    }
}

impl Render for BatchRenameDialog {
    #[allow(
        clippy::too_many_lines,
        reason = "the dialog's whole layout, top to bottom"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (items, preview) = self.evaluate();
        let title = t!("batch_rename.title").into_owned();
        let enabled = self.gate(&preview);
        let selected = items.len();
        let changed = preview.changed_count();
        let conflicts = preview.error_count();
        let regex_error = preview.regex_error.as_ref().map(ToString::to_string);
        let focus = self.focus.clone();

        let viewport = window.viewport_size();
        let modal_w = (viewport.width - theme::s_32() * 2.)
            .min(theme::scaled_px(1000.))
            .max(theme::scaled_px(560.));
        let modal_h = (viewport.height - theme::s_32() * 2.)
            .min(theme::scaled_px(760.))
            .max(theme::scaled_px(420.));

        let list = uniform_list(
            "batch-rename-rows",
            items.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.list_scroll)
        .w_full()
        .flex_1();

        let table: AnyElement = if items.is_empty() {
            div()
                .w_full()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::fs_13())
                .text_color(theme::text_subtle())
                .child(t!("batch_rename.empty").into_owned())
                .into_any_element()
        } else {
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .rounded(theme::r_8())
                .border_1()
                .border_color(theme::line())
                .bg(theme::surface())
                .overflow_hidden()
                .child(column_headers())
                .child(list)
                .into_any_element()
        };

        let banner = self.banner.clone().or_else(|| {
            regex_error.map(|message| {
                t!("batch_rename.notice.regex_error", message = message).into_owned()
            })
        });
        let loading = !self.pending.is_empty();

        let tabs = self.render_tabs(cx);
        let rules = self.render_rules(cx);
        let footer = self.render_footer(selected, changed, conflicts, enabled, cx);

        let panel = div()
            .id("batch-rename")
            .a11y(Role::Dialog, title.clone())
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.close_if_idle(cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(modal_w)
            .h(modal_h)
            .p(theme::s_16())
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .ui_font()
            .text_size(theme::fs_14())
            .text_color(theme::text())
            .child(header(title, cx))
            .child(tabs)
            .child(rules)
            .children(banner.map(banner_strip))
            .children(loading.then(|| caption(t!("batch_rename.notice.loading").into_owned())))
            .child(table)
            .child(footer);

        div()
            .id("batch-rename-veil")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_if_idle(cx)),
            )
            .child(panel)
    }
}

fn header(title: String, cx: &mut Context<BatchRenameDialog>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(theme::s_8())
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(
                    svg()
                        .path(Icon::Rename.path())
                        .size(theme::icon())
                        .text_color(theme::signal()),
                )
                .child(
                    div()
                        .text_size(theme::fs_15())
                        .font_weight(theme::FW_STRONG)
                        .child(title),
                ),
        )
        .child(
            icon_button(
                "batch-rename-close",
                Icon::Close,
                t!("batch_rename.close").into_owned(),
                cx.listener(|this, _: &ClickEvent, _, cx| this.close_if_idle(cx)),
            )
            .debug_selector(|| "batch-rename-close".to_owned())
            .into_any_element(),
        )
        .into_any_element()
}

fn column_headers() -> AnyElement {
    div()
        .w_full()
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .flex_none()
        .items_center()
        .gap(theme::s_8())
        .bg(theme::wash())
        .border_b_1()
        .border_color(theme::line())
        .text_size(theme::fs_12())
        .font_weight(theme::FW_STRONG)
        .text_color(theme::text_subtle())
        .child(div().w(theme::icon()).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(t!("batch_rename.col.old").into_owned()),
        )
        .child(div().w(theme::s_8()).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(t!("batch_rename.col.new").into_owned()),
        )
        .child(div().w(theme::s_24()).flex_none())
        .into_any_element()
}

fn banner_strip(text: String) -> AnyElement {
    div()
        .w_full()
        .flex_none()
        .p(theme::s_8())
        .rounded(theme::r_8())
        .bg(theme::danger_surface())
        .text_size(theme::fs_12())
        .text_color(theme::text())
        .child(text)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use arke_core::Entry;
    use arke_core::entry::EntryKind;
    use arke_core::fake::FakeFs;
    use gpui::TestAppContext;

    #[gpui::test]
    fn siblings_load_before_the_buttons_go_live(cx: &mut TestAppContext) {
        let fs = FakeFs::new();
        fs.insert_dir(r"C:\t", vec![file("a.txt"), file("b.txt")]);
        let items = vec![
            item(1, r"C:\t\a.txt", "a.txt"),
            item(2, r"C:\t\b.txt", "b.txt"),
        ];
        let (dialog, cx) = cx.add_window_view({
            let fs = Arc::clone(&fs) as Arc<dyn Fs>;
            move |window, cx| BatchRenameDialog::new(items, fs, Arc::new(StubShell), window, cx)
        });
        // Nothing typed yet: no row changes, so nothing to run.
        assert!(!dialog.read_with(cx, |dialog, _| dialog.execute_enabled()));
        dialog.update(cx, |dialog, cx| {
            if let Some(rule) = dialog.find_replace.rules.first_mut() {
                rule.find = "a".to_owned();
                rule.replace = "z".to_owned();
            }
            cx.notify();
        });
        wait_for(
            cx,
            &dialog,
            "siblings loaded",
            BatchRenameDialog::execute_enabled,
        );
        assert_eq!(
            dialog.update(cx, |dialog, _| dialog.changes()),
            vec![(PathBuf::from(r"C:\t\a.txt"), "z.txt".to_owned())]
        );
    }

    #[gpui::test]
    fn a_taken_name_blocks_the_buttons(cx: &mut TestAppContext) {
        let fs = FakeFs::new();
        fs.insert_dir(r"C:\t", vec![file("a.txt"), file("b.txt")]);
        let items = vec![item(7, r"C:\t\a.txt", "a.txt")];
        let (dialog, cx) = cx.add_window_view({
            let fs = Arc::clone(&fs) as Arc<dyn Fs>;
            move |window, cx| BatchRenameDialog::new(items, fs, Arc::new(StubShell), window, cx)
        });
        dialog.update(cx, |dialog, cx| {
            dialog.mode = RenameMode::Manual;
            dialog.edits.insert(7, "b.txt".to_owned());
            cx.notify();
        });
        wait_for(cx, &dialog, "siblings loaded", |dialog| {
            dialog.preview_rows()[0].status == RowStatus::ConflictExisting
        });
        assert!(!dialog.read_with(cx, |dialog, _| dialog.execute_enabled()));
    }

    /// Pressing a chip that is already on keeps what the page holds: the text typed, the numbers
    /// set, the count a position already had. Changing the kind drops that kind's cached fields,
    /// so the ones the new kind shows are built from the model.
    #[gpui::test]
    fn the_insert_chips_keep_the_page_in_step_with_the_fields(cx: &mut TestAppContext) {
        let fs = FakeFs::new();
        fs.insert_dir(r"C:\t", vec![file("a.txt")]);
        let (dialog, cx) = cx.add_window_view({
            let fs = Arc::clone(&fs) as Arc<dyn Fs>;
            move |window, cx| {
                BatchRenameDialog::new(
                    vec![item(1, r"C:\t\a.txt", "a.txt")],
                    fs,
                    Arc::new(StubShell),
                    window,
                    cx,
                )
            }
        });

        // The text chip, pressed again: what was typed stays.
        dialog.update(cx, |dialog, cx| {
            dialog.mode = RenameMode::Insert;
            dialog.insert.content = InsertContent::Text("x".to_owned());
            dialog.set_insert_content(InsertContent::Text(String::new()), cx);
            assert_eq!(
                dialog.insert.content,
                InsertContent::Text("x".to_owned()),
                "the text chip keeps what was typed"
            );
            assert_eq!(dialog.preview_rows()[0].new_name, "xa.txt");
        });

        // The number chip, pressed again: the numbers set stay.
        let numbers = NumberSpec {
            start: 5,
            step: 3,
            width: 2,
            style: NumberStyle::LowerAlpha,
        };
        dialog.update(cx, |dialog, cx| {
            dialog.insert.content = InsertContent::Sequence(numbers);
            dialog.set_insert_content(InsertContent::Sequence(NumberSpec::default()), cx);
            assert_eq!(
                dialog.insert.content,
                InsertContent::Sequence(numbers),
                "the number chip keeps the numbers"
            );
            assert_eq!(dialog.preview_rows()[0].new_name, "ea.txt");
            // Changing the kind drops the old kind's fields: they rebuild from the model.
            let field = cx.new(|cx| TextInput::new("", cx));
            dialog.inputs.insert("insert.text", field);
            dialog.set_insert_content(InsertContent::Text(String::new()), cx);
            assert!(
                !dialog.inputs.contains_key("insert.text"),
                "the old kind's text field is dropped"
            );
        });

        // The position chips: pressing the active one keeps the count, and changing the kind
        // drops the number field so it shows the model's value again.
        dialog.update(cx, |dialog, cx| {
            dialog.insert.position = InsertPosition::At {
                after: 0,
                from_end: false,
            };
            let field = cx.new(|cx| TextInput::new("", cx));
            dialog.inputs.insert("insert.after", field);
            dialog.set_insert_position(
                InsertPosition::At {
                    after: 2,
                    from_end: false,
                },
                cx,
            );
            assert_eq!(
                dialog.insert.position,
                InsertPosition::At {
                    after: 0,
                    from_end: false
                },
                "the active position chip keeps the count it had"
            );
            assert!(
                dialog.inputs.contains_key("insert.after"),
                "the same kind keeps its number field"
            );
            dialog.set_insert_position(
                InsertPosition::End {
                    include_extension: false,
                },
                cx,
            );
            assert!(
                !dialog.inputs.contains_key("insert.after"),
                "another kind drops the number field, which rebuilds from the model"
            );
            assert_eq!(
                dialog.insert.position,
                InsertPosition::End {
                    include_extension: false
                }
            );
        });
    }

    fn file(name: &str) -> Entry {
        Entry::new(name, EntryKind::File, 0, None, 0)
    }

    fn item(id: u64, path: &str, name: &str) -> RenameItem {
        RenameItem {
            id,
            path: PathBuf::from(path),
            name: name.to_owned(),
            is_dir: false,
            size: 0,
            modified: None,
            created: None,
        }
    }

    fn wait_for<T: 'static>(
        cx: &mut gpui::VisualTestContext,
        entity: &Entity<T>,
        what: &str,
        pred: impl Fn(&T) -> bool,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            cx.run_until_parked();
            if entity.update(cx, |entity, _| pred(entity)) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The dialog only ever asks the shell for a picker, which the tests never press.
    struct StubShell;

    impl Shell for StubShell {
        fn load_places(&self) -> Vec<crate::shell::Place> {
            Vec::new()
        }

        fn open(
            &self,
            _: &Path,
            _: Option<arke_core::SortSpec>,
        ) -> Result<(), crate::shell::ShellError> {
            Err(crate::shell::ShellError::Unsupported)
        }

        fn expand_env(&self, input: &str) -> String {
            input.to_owned()
        }

        fn format_time(&self, _: std::time::SystemTime) -> String {
            String::new()
        }

        fn file_op(
            &self,
            _: &crate::shell::FileOp,
            _: Option<isize>,
        ) -> Result<crate::shell::OpOutcome, crate::shell::ShellError> {
            Err(crate::shell::ShellError::Unsupported)
        }

        fn set_clipboard_files(
            &self,
            _: &crate::shell::ClipboardFiles,
        ) -> Result<u32, crate::shell::ShellError> {
            Err(crate::shell::ShellError::Unsupported)
        }

        fn clipboard_files(
            &self,
        ) -> Result<Option<(crate::shell::ClipboardFiles, u32)>, crate::shell::ShellError> {
            Ok(None)
        }

        fn clear_clipboard_if(&self, _: u32) {}

        fn open_video_player(
            &self,
            _: &Path,
            _: crate::shell::VideoOpenOptions,
        ) -> Result<
            (
                Box<dyn crate::shell::VideoPlayerHandle>,
                flume::Receiver<crate::shell::VideoEvent>,
            ),
            crate::shell::ShellError,
        > {
            Err(crate::shell::ShellError::Unsupported)
        }

        fn shell_menu(
            &self,
            _: &[PathBuf],
            _: bool,
            _: bool,
        ) -> Result<crate::shell::ShellMenu, crate::shell::ShellError> {
            Err(crate::shell::ShellError::Unsupported)
        }

        fn invoke_shell_menu(
            &self,
            _: u64,
            _: u32,
            _: (i32, i32),
            _: Option<isize>,
        ) -> Result<(), crate::shell::ShellError> {
            Err(crate::shell::ShellError::Unsupported)
        }

        fn clipboard_seq(&self) -> u32 {
            0
        }

        fn clipboard_has_files(&self) -> bool {
            false
        }

        fn is_local_disk(&self, _: &Path) -> bool {
            true
        }

        fn is_fixed_disk(&self, _: &Path) -> bool {
            true
        }

        fn file_icon(&self, _: &Path, _: u32) -> Option<arke_core::thumbs::Thumbnail> {
            None
        }

        fn release_shell_menu(&self, _: u64) {}

        fn set_clipboard_text(&self, _: &str) -> Result<(), crate::shell::ShellError> {
            Ok(())
        }

        fn reveal_in_explorer(&self, _: &Path, _: bool) -> Result<(), crate::shell::ShellError> {
            Err(crate::shell::ShellError::Unsupported)
        }

        fn decode_ansi(&self, bytes: &[u8]) -> String {
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}
