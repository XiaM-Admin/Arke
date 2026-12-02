//! Tab file comparison UI:
//! - [`TabComparePicker`]: modal listing other open folder tabs to compare with the clicked tab.
//! - [`TabCompareResultDialog`]: Beyond Compare-inspired side-by-side dual-column comparison modal
//!   running single-pass SHA-1 / MD5 / CRC32 checksums on a background thread, with byte-level
//!   progress, top-level error state, filename + status filtering, swap sides, virtualized
//!   dual-column `uniform_list`, and a bottom side-by-side Checksum Inspector.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use arke_core::filetype::{FileKind, kind_for_extension};
use arke_core::format::format_size;
use arke_core::tab_compare::{
    CompareProgress, ComparedFile, DiffReason, FileHashes, TabCompareOutcome, TabFileStatus,
    compare_tab_files, hash_pair,
};
use arke_core::{Entry, Fs};
use gpui::{
    AnimationExt, AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    Focusable, KeyBinding, MouseButton, ScrollStrategy, Subscription, Task,
    UniformListScrollHandle, Window, actions, div, prelude::*, relative, svg, uniform_list,
};
use rust_i18n::t;

use super::Workspace;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::explorer::{kind_icon, spawn_thread};
use crate::settings::SettingsStore;
use crate::shell::Shell;
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{self, UiFont as _};

actions!(
    tab_compare,
    [
        PickerUp,
        PickerDown,
        PickerConfirm,
        PickerCancel,
        ResultUp,
        ResultDown,
        ResultClose,
    ]
);

const PICKER_CONTEXT: &str = "TabComparePicker";
const RESULT_CONTEXT: &str = "TabCompareResult";
const MONO_FONT: &str = "Cascadia Mono";
const COL_SIZE_W: f32 = 80.;
const COL_DATE_W: f32 = 132.;
const GUTTER_W: f32 = 44.;

pub(super) fn bind_keys(cx: &mut App) {
    let picker = Some(PICKER_CONTEXT);
    let result = Some(RESULT_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", PickerUp, picker),
        KeyBinding::new("down", PickerDown, picker),
        KeyBinding::new("enter", PickerConfirm, picker),
        KeyBinding::new("escape", PickerCancel, picker),
        KeyBinding::new("up", ResultUp, result),
        KeyBinding::new("down", ResultDown, result),
        KeyBinding::new("escape", ResultClose, result),
    ]);
}

/// Snapshot of one comparable open tab.
#[derive(Clone, Debug)]
pub(super) struct TabCompareSource {
    pub(super) title: String,
    pub(super) path: PathBuf,
    pub(super) entries: Option<Arc<Vec<Entry>>>,
}

#[derive(Clone, Debug)]
struct TabCandidate {
    source: TabCompareSource,
    is_active: bool,
    same_folder: bool,
}

enum PickerEvent {
    Chosen(TabCompareSource),
    Closed,
}

impl EventEmitter<PickerEvent> for TabComparePicker {}

/// Modal asking the user which other open folder tab to compare against.
pub(crate) struct TabComparePicker {
    source: TabCompareSource,
    candidates: Vec<TabCandidate>,
    /// Index into `candidates` of the highlighted selectable row (`None` when all are disabled).
    highlighted: Option<usize>,
    focus: FocusHandle,
}

impl Focusable for TabComparePicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TabComparePicker {
    fn new(
        source: TabCompareSource,
        candidates: Vec<TabCandidate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let highlighted = candidates.iter().position(|c| !c.same_folder);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            source,
            candidates,
            highlighted,
            focus,
        }
    }

    fn move_highlight(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(cur) = self.highlighted else {
            return;
        };
        let next = if forward {
            ((cur + 1)..self.candidates.len())
                .find(|&ix| !self.candidates[ix].same_folder)
                .or_else(|| (0..=cur).find(|&ix| !self.candidates[ix].same_folder))
        } else {
            (0..cur)
                .rev()
                .find(|&ix| !self.candidates[ix].same_folder)
                .or_else(|| {
                    (cur..self.candidates.len())
                        .rev()
                        .find(|&ix| !self.candidates[ix].same_folder)
                })
        };
        if let Some(ix) = next {
            self.highlighted = Some(ix);
            cx.notify();
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.highlighted else {
            return;
        };
        let Some(cand) = self.candidates.get(ix) else {
            return;
        };
        if cand.same_folder {
            return;
        }
        cx.emit(PickerEvent::Chosen(cand.source.clone()));
    }

    fn cancel(cx: &mut Context<Self>) {
        cx.emit(PickerEvent::Closed);
    }

    #[cfg(test)]
    pub(crate) fn candidate_states_for_test(&self) -> Vec<(String, bool)> {
        self.candidates
            .iter()
            .map(|c| (c.source.title.clone(), c.same_folder))
            .collect()
    }

    #[cfg(test)]
    pub(crate) const fn highlighted_for_test(&self) -> Option<usize> {
        self.highlighted
    }

    #[cfg(test)]
    pub(crate) fn choose_for_test(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(cand) = self.candidates.get(ix)
            && !cand.same_folder
        {
            self.highlighted = Some(ix);
            cx.emit(PickerEvent::Chosen(cand.source.clone()));
        }
    }

    fn render_row(&self, ix: usize, cand: &TabCandidate, cx: &mut Context<Self>) -> AnyElement {
        let disabled = cand.same_folder;
        let selected = !disabled && self.highlighted == Some(ix);
        let path_str = cand.source.path.display().to_string();
        let tag = if disabled {
            Some(t!("tab_compare.same_folder").into_owned())
        } else if cand.is_active {
            Some(t!("tab_compare.active_tab").into_owned())
        } else {
            None
        };
        div()
            .id(("tab-compare-cand", ix))
            .a11y_lazy(gpui::Role::ListBoxOption, || {
                crate::a11y::item_label(&cand.source.title, &[&path_str])
            })
            .aria_selected(selected)
            .h(theme::h_row() + theme::s_8())
            .px(theme::s_12())
            .flex()
            .items_center()
            .gap(theme::s_8())
            .rounded(theme::r_8())
            .when(disabled, |d| d.text_color(theme::text_disabled()))
            .when(!disabled, |d| {
                d.cursor_pointer()
                    .when(selected, |d| d.bg(theme::list_selection(true)))
                    .when(!selected, |d| d.hover(|s| s.bg(theme::wash())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.highlighted = Some(ix);
                        this.confirm(cx);
                    }))
            })
            .child(kind_icon(FileKind::Folder, theme::icon()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::s_2())
                    .child(
                        div()
                            .truncate()
                            .font_weight(theme::FW_STRONG)
                            .child(cand.source.title.clone()),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_start()
                            .text_size(theme::fs_12())
                            .text_color(if disabled {
                                theme::text_disabled()
                            } else {
                                theme::text_subtle()
                            })
                            .child(path_str),
                    ),
            )
            .when_some(tag, |d, label| {
                d.child(
                    div()
                        .flex_none()
                        .px(theme::s_6())
                        .py(theme::s_2())
                        .rounded(theme::r_4())
                        .bg(theme::wash())
                        .text_size(theme::fs_11())
                        .text_color(if disabled {
                            theme::text_disabled()
                        } else {
                            theme::text_muted()
                        })
                        .child(label),
                )
            })
            .into_any_element()
    }

    fn render_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let title = t!("tab_compare.picker_title").into_owned();
        let subtitle = t!(
            "tab_compare.picker_subtitle",
            name = self.source.title,
            path = self.source.path.display()
        )
        .into_owned();
        let rows: Vec<AnyElement> = self
            .candidates
            .iter()
            .enumerate()
            .map(|(ix, cand)| self.render_row(ix, cand, cx))
            .collect();
        let empty = rows.is_empty();

        div()
            .id("tab-compare-picker")
            .a11y(gpui::Role::Dialog, title.clone())
            .key_context(PICKER_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &PickerUp, _, cx| this.move_highlight(false, cx)))
            .on_action(cx.listener(|this, _: &PickerDown, _, cx| this.move_highlight(true, cx)))
            .on_action(cx.listener(|this, _: &PickerConfirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &PickerCancel, _, cx| Self::cancel(cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(theme::scaled_px(480.))
            .p(theme::s_20())
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .ui_font()
            .text_size(theme::fs_14())
            .text_color(theme::text())
            .child(modal_header(
                title,
                "tab-compare-picker-x",
                cx.listener(|_, _: &ClickEvent, _, cx| Self::cancel(cx)),
            ))
            .child(
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(subtitle),
            )
            .child(
                div()
                    .id("tab-compare-picker-list")
                    .max_h(theme::scaled_px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .when(empty, |d| {
                        d.child(
                            div()
                                .h(theme::h_row())
                                .px(theme::s_8())
                                .flex()
                                .items_center()
                                .text_color(theme::text_subtle())
                                .child(t!("tab_compare.no_other_tabs").into_owned()),
                        )
                    })
                    .children(rows),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme::s_8())
                    .child(secondary_button(
                        "tab-compare-picker-cancel",
                        t!("tab_compare.cancel").into_owned(),
                        cx.listener(|_, _: &ClickEvent, _, cx| Self::cancel(cx)),
                    )),
            )
            .into_any_element()
    }
}

impl Render for TabComparePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("tab-compare-picker-veil")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| Self::cancel(cx)),
            )
            .child(self.render_panel(cx))
            .with_animation(
                "tab-compare-picker-appear",
                crate::motion::enter(),
                |el, t| crate::motion::slide_in(el, t, 0., 0.),
            )
    }
}

/// Which category of compared files is shown in the dual-column list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResultFilter {
    All,
    Differs,
    Same,
    OnlyLeft,
    OnlyRight,
    Issues,
}

impl ResultFilter {
    const fn matches(self, status: &TabFileStatus) -> bool {
        match self {
            Self::All => true,
            Self::Differs => matches!(status, TabFileStatus::Differs(_)),
            Self::Same => matches!(status, TabFileStatus::Same),
            Self::OnlyLeft => matches!(status, TabFileStatus::OnlyLeft),
            Self::OnlyRight => matches!(status, TabFileStatus::OnlyRight),
            Self::Issues => matches!(
                status,
                TabFileStatus::CloudPlaceholder | TabFileStatus::Unreadable(_)
            ),
        }
    }
}

/// Top-level lifecycle stage of [`TabCompareResultDialog`].
#[derive(Clone, Debug)]
pub(crate) enum CompareStage {
    Running(CompareProgress),
    Complete(TabCompareOutcome),
    Failed(String),
}

enum CompareMsg {
    Progress(CompareProgress),
    Finished(std::io::Result<Option<TabCompareOutcome>>),
}

enum ResultEvent {
    Closed,
}

impl EventEmitter<ResultEvent> for TabCompareResultDialog {}

/// Side-by-side dual-column comparison modal with live progress, top-level error handling,
/// filename + status filters, swap sides, virtualized dual-column `uniform_list`, and a bottom
/// side-by-side Checksum Inspector.
pub(crate) struct TabCompareResultDialog {
    left: TabCompareSource,
    right: TabCompareSource,
    fs: Arc<dyn Fs>,
    shell: Arc<dyn Shell>,
    show_hidden: bool,
    run_id: u64,
    hash_seq: u64,
    cancel: Arc<AtomicBool>,
    stage: CompareStage,
    filter: ResultFilter,
    filter_input: Entity<TextInput>,
    name_query: String,
    /// Canonical index into `outcome.files` (never the filtered list index).
    selected_file: Option<usize>,
    /// Currently running on-demand `hash_pair`: `(run_id, hash_seq, file_ix)`.
    hashing_file: Option<(u64, u64, usize)>,
    /// Visual feedback for which checksum field was just copied: `(file_ix, field_tag)`.
    copied_tag: Option<(usize, &'static str)>,
    list_scroll: UniformListScrollHandle,
    scrollbar_drag: crate::scrollbar::ScrollbarDrag,
    focus: FocusHandle,
    _filter_sub: Subscription,
    #[allow(
        dead_code,
        reason = "task handles kept alive until next run or dialog drop"
    )]
    compare_task: Option<Task<()>>,
    #[allow(
        dead_code,
        reason = "task handles kept alive until next run or dialog drop"
    )]
    hash_task: Option<Task<()>>,
}

impl Drop for TabCompareResultDialog {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Focusable for TabCompareResultDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TabCompareResultDialog {
    fn new(
        left: TabCompareSource,
        right: TabCompareSource,
        fs: Arc<dyn Fs>,
        shell: Arc<dyn Shell>,
        show_hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let filter_input =
            cx.new(|cx| TextInput::new(t!("tab_compare.filter_placeholder").into_owned(), cx));
        let filter_sub = cx.subscribe_in(
            &filter_input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::Changed => {
                    this.name_query = input.read(cx).text().trim().to_lowercase();
                    this.reconcile_selection(cx);
                    cx.notify();
                }
                InputEvent::Cancel => {
                    if this.name_query.is_empty() {
                        this.close(cx);
                    } else {
                        input.update(cx, |inp, cx| inp.set_text("", cx));
                        this.name_query.clear();
                        this.reconcile_selection(cx);
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }
                }
                InputEvent::Confirm => {
                    window.focus(&this.focus, cx);
                }
            },
        );

        let mut this = Self {
            left,
            right,
            fs,
            shell,
            show_hidden,
            run_id: 0,
            hash_seq: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            stage: CompareStage::Running(CompareProgress::default()),
            filter: ResultFilter::All,
            filter_input,
            name_query: String::new(),
            selected_file: None,
            hashing_file: None,
            copied_tag: None,
            list_scroll: UniformListScrollHandle::new(),
            scrollbar_drag: crate::scrollbar::ScrollbarDrag::default(),
            focus,
            _filter_sub: filter_sub,
            compare_task: None,
            hash_task: None,
        };
        this.start_run(true, cx);
        this
    }

    fn start_run(&mut self, use_snapshots: bool, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.run_id = self.run_id.wrapping_add(1);
        self.hash_seq = self.hash_seq.wrapping_add(1);
        let run_id = self.run_id;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        self.hashing_file = None;
        self.hash_task = None;
        self.selected_file = None;
        self.copied_tag = None;
        self.stage = CompareStage::Running(CompareProgress::default());

        let fs = Arc::clone(&self.fs);
        let left_dir = self.left.path.clone();
        let right_dir = self.right.path.clone();
        let left_entries = use_snapshots.then(|| self.left.entries.clone()).flatten();
        let right_entries = use_snapshots.then(|| self.right.entries.clone()).flatten();
        let show_hidden = self.show_hidden;
        let (tx, rx) = flume::unbounded::<CompareMsg>();

        spawn_thread("tab-compare", move || {
            let result = compare_tab_files(
                fs.as_ref(),
                &left_dir,
                left_entries.as_deref().map(Vec::as_slice),
                &right_dir,
                right_entries.as_deref().map(Vec::as_slice),
                show_hidden,
                &cancel,
                &mut |progress| {
                    let _ = tx.send(CompareMsg::Progress(progress));
                },
            );
            let _ = tx.send(CompareMsg::Finished(result));
        });

        self.compare_task = Some(cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv_async().await {
                let mut latest_progress = None;
                let mut finished = None;
                match msg {
                    CompareMsg::Progress(pg) => latest_progress = Some(pg),
                    CompareMsg::Finished(res) => finished = Some(res),
                }
                while let Ok(extra) = rx.try_recv() {
                    match extra {
                        CompareMsg::Progress(pg) => latest_progress = Some(pg),
                        CompareMsg::Finished(res) => {
                            finished = Some(res);
                            break;
                        }
                    }
                }
                let keep_going = this.update(cx, |this, cx| {
                    if this.run_id != run_id {
                        return false;
                    }
                    if let Some(result) = finished {
                        match result {
                            Ok(Some(outcome)) => {
                                this.stage = CompareStage::Complete(outcome);
                                this.reconcile_selection(cx);
                            }
                            Ok(None) => {}
                            Err(err) => {
                                this.stage = CompareStage::Failed(err.to_string());
                            }
                        }
                        cx.notify();
                        return false;
                    }
                    if let Some(pg) = latest_progress
                        && matches!(this.stage, CompareStage::Running(_))
                    {
                        this.stage = CompareStage::Running(pg);
                        cx.notify();
                    }
                    true
                });
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Swaps Left and Right columns in place without re-reading disk contents.
    fn swap_sides(&mut self, cx: &mut Context<Self>) {
        if matches!(self.stage, CompareStage::Running(_)) {
            return;
        }
        self.hash_seq = self.hash_seq.wrapping_add(1);
        self.hashing_file = None;
        self.hash_task = None;
        self.copied_tag = None;
        std::mem::swap(&mut self.left, &mut self.right);
        self.filter = match self.filter {
            ResultFilter::OnlyLeft => ResultFilter::OnlyRight,
            ResultFilter::OnlyRight => ResultFilter::OnlyLeft,
            other => other,
        };
        if let CompareStage::Complete(outcome) = &mut self.stage {
            for row in &mut outcome.files {
                std::mem::swap(&mut row.left_name, &mut row.right_name);
                std::mem::swap(&mut row.left_size, &mut row.right_size);
                std::mem::swap(&mut row.left_modified, &mut row.right_modified);
                std::mem::swap(&mut row.left_hashes, &mut row.right_hashes);
                row.status = match &row.status {
                    TabFileStatus::OnlyLeft => TabFileStatus::OnlyRight,
                    TabFileStatus::OnlyRight => TabFileStatus::OnlyLeft,
                    other => other.clone(),
                };
                if let Some(name) = row.left_name.as_ref().or(row.right_name.as_ref()) {
                    row.name = Arc::clone(name);
                }
            }
            std::mem::swap(
                &mut outcome.summary.only_left,
                &mut outcome.summary.only_right,
            );
        }
        self.reconcile_selection(cx);
        cx.notify();
    }

    fn visible_indices(&self) -> Vec<usize> {
        let CompareStage::Complete(outcome) = &self.stage else {
            return Vec::new();
        };
        outcome
            .files
            .iter()
            .enumerate()
            .filter_map(|(ix, f)| {
                let name_ok =
                    self.name_query.is_empty() || f.name.to_lowercase().contains(&self.name_query);
                (name_ok && self.filter.matches(&f.status)).then_some(ix)
            })
            .collect()
    }

    /// Ensures `selected_file` (canonical index into `outcome.files`) stays visible under the
    /// active filter and filename query, snapping to the first differing or visible item if needed.
    fn reconcile_selection(&mut self, _cx: &mut Context<Self>) {
        let visible = self.visible_indices();
        if self.selected_file.is_some_and(|ix| visible.contains(&ix)) {
            return;
        }
        let next = if let CompareStage::Complete(outcome) = &self.stage {
            visible
                .iter()
                .copied()
                .find(|&ix| matches!(outcome.files[ix].status, TabFileStatus::Differs(_)))
                .or_else(|| visible.first().copied())
        } else {
            None
        };
        self.selected_file = next;
        if let Some(sel) = next
            && let Some(pos) = visible.iter().position(|&ix| ix == sel)
        {
            self.list_scroll.scroll_to_item(pos, ScrollStrategy::Top);
        }
    }

    fn set_filter(&mut self, filter: ResultFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.reconcile_selection(cx);
        cx.notify();
    }

    fn move_selection(&mut self, forward: bool, cx: &mut Context<Self>) {
        let visible = self.visible_indices();
        if visible.is_empty() {
            return;
        }
        let next_pos = match self
            .selected_file
            .and_then(|sel| visible.iter().position(|&ix| ix == sel))
        {
            Some(pos) if forward => (pos + 1).min(visible.len() - 1),
            Some(pos) => pos.saturating_sub(1),
            None => 0,
        };
        self.selected_file = Some(visible[next_pos]);
        self.list_scroll
            .scroll_to_item(next_pos, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn compute_selected_hashes(&mut self, file_ix: usize, cx: &mut Context<Self>) {
        if self.hashing_file.is_some() {
            return;
        }
        let CompareStage::Complete(outcome) = &self.stage else {
            return;
        };
        let Some(row) = outcome.files.get(file_ix) else {
            return;
        };
        let (Some(left_name), Some(right_name)) = (&row.left_name, &row.right_name) else {
            return;
        };

        let run_id = self.run_id;
        self.hash_seq = self.hash_seq.wrapping_add(1);
        let hash_seq = self.hash_seq;
        let cancel = Arc::clone(&self.cancel);
        self.hashing_file = Some((run_id, hash_seq, file_ix));
        let fs = Arc::clone(&self.fs);
        let left_path = self.left.path.join(&**left_name);
        let right_path = self.right.path.join(&**right_name);
        let (tx, rx) = flume::bounded(1);

        spawn_thread("tab-compare-pair", move || {
            let res = hash_pair(fs.as_ref(), &left_path, &right_path, &cancel);
            let _ = tx.send(res);
        });

        self.hash_task = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = rx.recv_async().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.run_id != run_id || this.hash_seq != hash_seq {
                    return;
                }
                if this.hashing_file == Some((run_id, hash_seq, file_ix)) {
                    this.hashing_file = None;
                }
                let CompareStage::Complete(outcome) = &mut this.stage else {
                    return;
                };
                let Some(row) = outcome.files.get_mut(file_ix) else {
                    return;
                };
                match result {
                    Ok(Some(pair)) => {
                        row.left_hashes = Some(pair.left);
                        row.right_hashes = Some(pair.right);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        row.status = TabFileStatus::Unreadable(err);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn copy_text(
        &mut self,
        file_ix: usize,
        tag: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let shell = Arc::clone(&self.shell);
        spawn_thread("tab-compare-copy", move || {
            let _ = shell.set_clipboard_text(&text);
        });
        self.copied_tag = Some((file_ix, tag));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        cx.emit(ResultEvent::Closed);
    }

    #[cfg(test)]
    pub(crate) const fn stage_for_test(&self) -> &CompareStage {
        &self.stage
    }

    #[cfg(test)]
    pub(crate) const fn selected_for_test(&self) -> Option<usize> {
        self.selected_file
    }

    #[cfg(test)]
    pub(crate) const fn run_id_for_test(&self) -> u64 {
        self.run_id
    }

    #[cfg(test)]
    pub(crate) fn set_filter_for_test(&mut self, filter: ResultFilter, cx: &mut Context<Self>) {
        self.set_filter(filter, cx);
    }

    #[cfg(test)]
    pub(crate) fn set_name_query_for_test(&mut self, query: &str, cx: &mut Context<Self>) {
        self.name_query = query.trim().to_lowercase();
        self.reconcile_selection(cx);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn swap_sides_for_test(&mut self, cx: &mut Context<Self>) {
        self.swap_sides(cx);
    }

    #[cfg(test)]
    pub(crate) fn visible_count_for_test(&self) -> usize {
        self.visible_indices().len()
    }

    #[cfg(test)]
    pub(crate) fn side_titles_for_test(&self) -> (String, String) {
        (self.left.title.clone(), self.right.title.clone())
    }

    #[cfg(test)]
    pub(crate) fn select_for_test(&mut self, file_ix: usize, cx: &mut Context<Self>) {
        self.selected_file = Some(file_ix);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn compute_hashes_for_test(&mut self, file_ix: usize, cx: &mut Context<Self>) {
        self.compute_selected_hashes(file_ix, cx);
    }

    #[cfg(test)]
    pub(crate) fn recompare_for_test(&mut self, cx: &mut Context<Self>) {
        self.start_run(false, cx);
    }

    #[cfg(test)]
    pub(crate) fn cancel_flag_for_test(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    #[cfg(test)]
    pub(crate) fn progress_ratio_for_test(pg: &CompareProgress) -> f32 {
        progress_fraction(pg)
    }

    fn format_modified(&self, time: Option<SystemTime>) -> String {
        time.map_or_else(String::new, |t| {
            if crate::prefs::full_dates() {
                self.shell.format_time(t)
            } else {
                self.shell.format_time_short(t)
            }
        })
    }

    fn render_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let CompareStage::Complete(outcome) = &self.stage else {
            return Vec::new();
        };
        let visible = self.visible_indices();
        range
            .filter_map(|vis_ix| {
                let file_ix = *visible.get(vis_ix)?;
                let row = outcome.files.get(file_ix)?;
                Some(self.render_dual_row(file_ix, row, cx))
            })
            .collect()
    }

    fn render_side_cell(
        &self,
        name: Option<&str>,
        size: Option<u64>,
        modified: Option<SystemTime>,
        status: &TabFileStatus,
        is_left: bool,
    ) -> AnyElement {
        let Some(name) = name else {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(theme::wash())
                .into_any_element();
        };
        let text_color = match status {
            TabFileStatus::Differs(_) => theme::diff_changed(),
            TabFileStatus::OnlyLeft if is_left => theme::diff_unique(),
            TabFileStatus::OnlyRight if !is_left => theme::diff_unique(),
            TabFileStatus::Unreadable(_) => theme::danger(),
            TabFileStatus::CloudPlaceholder => theme::text_muted(),
            _ => theme::text(),
        };
        let size_str = size.map_or_else(String::new, format_size);
        let date_str = self.format_modified(modified);
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map_or_default(str::to_lowercase);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(theme::s_8())
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(kind_icon(kind_for_extension(&ext), theme::icon()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::fs_13())
                    .text_color(text_color)
                    .child(name.to_owned()),
            )
            .child(
                div()
                    .w(theme::scaled_px(COL_SIZE_W))
                    .flex_none()
                    .text_right()
                    .text_size(theme::fs_12())
                    .text_color(if matches!(status, TabFileStatus::Differs(_)) {
                        text_color
                    } else {
                        theme::text_muted()
                    })
                    .child(size_str),
            )
            .child(
                div()
                    .w(theme::scaled_px(COL_DATE_W))
                    .flex_none()
                    .text_right()
                    .truncate()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_subtle())
                    .child(date_str),
            )
            .into_any_element()
    }

    fn render_dual_row(
        &self,
        file_ix: usize,
        row: &ComparedFile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.selected_file == Some(file_ix);
        let (glyph, color, tip) = gutter_symbol(&row.status);
        let left_cell = self.render_side_cell(
            row.left_name.as_deref(),
            row.left_size,
            row.left_modified,
            &row.status,
            true,
        );
        let right_cell = self.render_side_cell(
            row.right_name.as_deref(),
            row.right_size,
            row.right_modified,
            &row.status,
            false,
        );

        div()
            .id(("tab-compare-row", file_ix))
            .debug_selector(move || format!("tab-compare-row-{file_ix}"))
            .a11y_lazy(gpui::Role::ListItem, || {
                crate::a11y::item_label(&row.name, &[&tip])
            })
            .aria_selected(selected)
            .w_full()
            .h(theme::h_row())
            .pr(theme::s_12())
            .flex()
            .items_center()
            .border_b_1()
            .border_color(theme::line())
            .cursor_pointer()
            .when(selected, |d| d.bg(theme::list_selection(true)))
            .when(!selected, |d| d.hover(|s| s.bg(theme::wash())))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.selected_file = Some(file_ix);
                cx.notify();
            }))
            .child(left_cell)
            .child(
                div()
                    .w(theme::scaled_px(GUTTER_W))
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_x_1()
                    .border_color(theme::line())
                    .bg(theme::diff_wash(color))
                    .text_size(theme::fs_13())
                    .font_weight(theme::FW_STRONG)
                    .text_color(color)
                    .child(glyph),
            )
            .child(right_cell)
            .into_any_element()
    }

    fn render_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let CompareStage::Complete(outcome) = &self.stage else {
            return div().into_any_element();
        };
        let Some(file_ix) = self.selected_file else {
            return inspector_frame(
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_subtle())
                    .child(t!("tab_compare.select_hint").into_owned())
                    .into_any_element(),
            );
        };
        let Some(row) = outcome.files.get(file_ix) else {
            return div().into_any_element();
        };
        let (badge_text, badge_color) = status_badge(&row.status);
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s_8())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .child(status_pill(badge_text, badge_color))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(theme::FW_STRONG)
                            .child(row.name.to_string()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(format_pair_sizes(row)),
            );
        let body = self.render_inspector_body(file_ix, row, cx);
        inspector_frame(
            div()
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .child(header)
                .children(body)
                .into_any_element(),
        )
    }

    fn render_size_mismatch_prompt(
        &self,
        file_ix: usize,
        row: &ComparedFile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let computing = self.hashing_file == Some((self.run_id, self.hash_seq, file_ix));
        let left_sz = row.left_size.map_or_else(String::new, format_size);
        let right_sz = row.right_size.map_or_else(String::new, format_size);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s_12())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(
                        t!(
                            "tab_compare.hashes_skipped_hint",
                            left = left_sz,
                            right = right_sz
                        )
                        .into_owned(),
                    ),
            )
            .child(
                div()
                    .id("tab-compare-compute-hashes")
                    .a11y_button(t!("tab_compare.compute_hashes"))
                    .a11y_disabled(computing)
                    .h(theme::h_ctl_sm())
                    .px(theme::s_12())
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(theme::r_8())
                    .border_1()
                    .border_color(theme::line_strong())
                    .text_size(theme::fs_12())
                    .when(computing, |d| d.text_color(theme::text_disabled()))
                    .when(!computing, |d| {
                        d.cursor_pointer()
                            .text_color(theme::text())
                            .hover(|s| s.bg(theme::wash()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.compute_selected_hashes(file_ix, cx);
                            }))
                    })
                    .child(
                        if computing {
                            t!("tab_compare.computing_hashes")
                        } else {
                            t!("tab_compare.compute_hashes")
                        }
                        .into_owned(),
                    ),
            )
            .into_any_element()
    }

    fn render_inspector_body(
        &self,
        file_ix: usize,
        row: &ComparedFile,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        Some(match &row.status {
            TabFileStatus::Same => {
                let hashes = row.left_hashes.as_ref()?;
                self.hash_grid(file_ix, "same", hashes, None, cx)
            }
            TabFileStatus::Differs(DiffReason::SizeMismatch)
                if row.left_hashes.is_none() || row.right_hashes.is_none() =>
            {
                self.render_size_mismatch_prompt(file_ix, row, cx)
            }
            TabFileStatus::Differs(_) => {
                let (lh, rh) = (row.left_hashes.as_ref()?, row.right_hashes.as_ref()?);
                div()
                    .flex()
                    .items_start()
                    .gap(theme::s_16())
                    .child(div().flex_1().min_w_0().child(self.hash_grid(
                        file_ix,
                        "left",
                        lh,
                        Some((t!("tab_compare.left_side").into_owned(), rh)),
                        cx,
                    )))
                    .child(div().w(theme::s_2()).h_full().bg(theme::line()))
                    .child(div().flex_1().min_w_0().child(self.hash_grid(
                        file_ix,
                        "right",
                        rh,
                        Some((t!("tab_compare.right_side").into_owned(), lh)),
                        cx,
                    )))
                    .into_any_element()
            }
            TabFileStatus::OnlyLeft => div()
                .text_size(theme::fs_12())
                .text_color(theme::diff_unique())
                .child(format!(
                    "{}: {}",
                    t!("tab_compare.status_only_left"),
                    self.left.path.display()
                ))
                .into_any_element(),
            TabFileStatus::OnlyRight => div()
                .text_size(theme::fs_12())
                .text_color(theme::diff_unique())
                .child(format!(
                    "{}: {}",
                    t!("tab_compare.status_only_right"),
                    self.right.path.display()
                ))
                .into_any_element(),
            TabFileStatus::CloudPlaceholder => div()
                .text_size(theme::fs_12())
                .text_color(theme::text_muted())
                .child(t!("tab_compare.status_cloud").into_owned())
                .into_any_element(),
            TabFileStatus::Unreadable(reason) => div()
                .text_size(theme::fs_12())
                .text_color(theme::danger())
                .child(format!("{}: {reason}", t!("tab_compare.status_error")))
                .into_any_element(),
        })
    }

    fn hash_grid(
        &self,
        file_ix: usize,
        side_tag: &'static str,
        hashes: &FileHashes,
        peer: Option<(String, &FileHashes)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side_label = peer.as_ref().map(|(label, _)| label.clone());
        let sha1_diff = peer
            .as_ref()
            .is_some_and(|(_, other)| other.sha1 != hashes.sha1);
        let md5_diff = peer
            .as_ref()
            .is_some_and(|(_, other)| other.md5 != hashes.md5);
        let crc_diff = peer
            .as_ref()
            .is_some_and(|(_, other)| other.crc32 != hashes.crc32);

        let sha1_tag = match side_tag {
            "left" => "left-sha1",
            "right" => "right-sha1",
            _ => "same-sha1",
        };
        let md5_tag = match side_tag {
            "left" => "left-md5",
            "right" => "right-md5",
            _ => "same-md5",
        };
        let crc_tag = match side_tag {
            "left" => "left-crc32",
            "right" => "right-crc32",
            _ => "same-crc32",
        };

        div()
            .flex()
            .flex_col()
            .gap(theme::s_2())
            .when_some(side_label, |d, label| {
                d.child(
                    div()
                        .text_size(theme::fs_11())
                        .font_weight(theme::FW_STRONG)
                        .text_color(theme::text_muted())
                        .child(label),
                )
            })
            .child(self.hash_line(file_ix, "SHA-1", &hashes.sha1, sha1_diff, sha1_tag, cx))
            .child(self.hash_line(file_ix, "MD5", &hashes.md5, md5_diff, md5_tag, cx))
            .child(self.hash_line(file_ix, "CRC32", &hashes.crc32, crc_diff, crc_tag, cx))
            .into_any_element()
    }

    fn hash_line(
        &self,
        file_ix: usize,
        label: &'static str,
        value: &str,
        highlight_diff: bool,
        tag: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let copied = self.copied_tag == Some((file_ix, tag));
        let to_copy = value.to_owned();
        div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .text_size(theme::fs_12())
            .child(
                div()
                    .w(theme::scaled_px(48.))
                    .flex_none()
                    .text_color(theme::text_subtle())
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(MONO_FONT)
                    .text_color(if highlight_diff {
                        theme::diff_changed()
                    } else {
                        theme::text()
                    })
                    .child(value.to_owned()),
            )
            .child(
                div()
                    .id((tag, file_ix))
                    .a11y_button(t!("tab_compare.copy_hash"))
                    .flex_none()
                    .px(theme::s_6())
                    .py(theme::s_2())
                    .rounded(theme::r_4())
                    .cursor_pointer()
                    .text_size(theme::fs_11())
                    .text_color(if copied {
                        theme::synced()
                    } else {
                        theme::text_muted()
                    })
                    .hover(|s| s.bg(theme::wash()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.copy_text(file_ix, tag, to_copy.clone(), cx);
                    }))
                    .child(
                        if copied {
                            t!("tab_compare.copied")
                        } else {
                            t!("tab_compare.copy_hash")
                        }
                        .into_owned(),
                    ),
            )
            .into_any_element()
    }

    fn render_toolbar_filters(
        &self,
        outcome: &TabCompareOutcome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = outcome.summary;
        let issues = s.skipped_cloud + s.unreadable;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s_4())
            .child(self.filter_chip(
                "filter-all",
                ResultFilter::All,
                "*",
                t!("tab_compare.filter_all", count = s.total).into_owned(),
                None,
                cx,
            ))
            .child(self.filter_chip(
                "filter-differs",
                ResultFilter::Differs,
                "≠",
                t!("tab_compare.filter_differs", count = s.differs).into_owned(),
                Some(theme::diff_changed()),
                cx,
            ))
            .child(self.filter_chip(
                "filter-same",
                ResultFilter::Same,
                "=",
                t!("tab_compare.filter_same", count = s.same).into_owned(),
                Some(theme::synced()),
                cx,
            ))
            .child(self.filter_chip(
                "filter-only-left",
                ResultFilter::OnlyLeft,
                "◀",
                t!("tab_compare.filter_only_left", count = s.only_left).into_owned(),
                Some(theme::diff_unique()),
                cx,
            ))
            .child(self.filter_chip(
                "filter-only-right",
                ResultFilter::OnlyRight,
                "▶",
                t!("tab_compare.filter_only_right", count = s.only_right).into_owned(),
                Some(theme::diff_unique()),
                cx,
            ))
            .when(issues > 0, |d| {
                d.child(self.filter_chip(
                    "filter-issues",
                    ResultFilter::Issues,
                    "!",
                    t!("tab_compare.filter_issues", count = issues).into_owned(),
                    Some(theme::danger()),
                    cx,
                ))
            })
            .into_any_element()
    }

    fn render_toolbar(&self, outcome: &TabCompareOutcome, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme::s_8())
            .child(self.render_toolbar_filters(outcome, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_6())
                    .child(
                        div()
                            .w(theme::scaled_px(200.))
                            .h(theme::h_ctl_sm())
                            .px(theme::s_8())
                            .flex()
                            .items_center()
                            .gap(theme::s_6())
                            .rounded(theme::r_8())
                            .border_1()
                            .border_color(theme::line())
                            .bg(theme::wash())
                            .child(
                                svg()
                                    .path(Icon::Search.path())
                                    .size(theme::icon_sm())
                                    .flex_none()
                                    .text_color(theme::text_subtle()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(self.filter_input.clone()),
                            ),
                    )
                    .child(toolbar_action_button(
                        "tab-compare-swap",
                        "⇄",
                        t!("tab_compare.swap").into_owned(),
                        cx.listener(|this, _: &ClickEvent, _, cx| this.swap_sides(cx)),
                    ))
                    .child(toolbar_icon_button(
                        "tab-compare-refresh",
                        Icon::Refresh,
                        t!("tab_compare.recompare").into_owned(),
                        cx.listener(|this, _: &ClickEvent, _, cx| this.start_run(false, cx)),
                    )),
            )
            .into_any_element()
    }

    fn render_running(pg: &CompareProgress) -> AnyElement {
        let ratio = progress_fraction(pg);
        let pct = (ratio * 100.).round() as u32;
        let files_label = t!(
            "tab_compare.progress_files",
            done = pg.done_files,
            total = pg.total_files
        )
        .into_owned();
        let bytes_label = if pg.total_bytes > 0 {
            format!(
                "{} / {} ({pct}%)",
                format_size(pg.done_bytes),
                format_size(pg.total_bytes)
            )
        } else {
            format!("{pct}%")
        };
        div()
            .py(theme::s_24())
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(theme::fs_13())
                    .child(t!("tab_compare.comparing").into_owned())
                    .child(div().text_color(theme::text_muted()).child(bytes_label)),
            )
            .child(
                div()
                    .h(theme::s_6())
                    .w_full()
                    .rounded(theme::R_FULL)
                    .bg(theme::wash_strong())
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .rounded(theme::R_FULL)
                            .bg(theme::signal()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s_12())
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(files_label)
                    .when(!pg.current_file.is_empty(), |d| {
                        d.child(div().flex_1().min_w_0().truncate().text_right().child(
                            t!("tab_compare.current_file", name = pg.current_file).into_owned(),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn render_complete(
        &self,
        outcome: &TabCompareOutcome,
        visible: &[usize],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = outcome.summary;
        let list_area: AnyElement = if visible.is_empty() {
            div()
                .flex_1()
                .min_h(theme::scaled_px(180.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::fs_13())
                .text_color(theme::text_subtle())
                .child(
                    if s.total == 0 {
                        t!("tab_compare.empty")
                    } else {
                        t!("tab_compare.empty_filtered")
                    }
                    .into_owned(),
                )
                .into_any_element()
        } else {
            let list = uniform_list(
                "tab-compare-rows",
                visible.len(),
                cx.processor(move |this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
            )
            .track_scroll(&self.list_scroll)
            .w_full()
            .flex_1();
            div()
                .relative()
                .w_full()
                .flex_1()
                .min_h(theme::scaled_px(180.))
                .flex()
                .flex_col()
                .child(list)
                .child(crate::scrollbar::scrollbar(
                    self.list_scroll.0.borrow().base_handle.clone(),
                    Rc::clone(&self.scrollbar_drag),
                ))
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(self.render_toolbar(outcome, cx))
            .child(
                div()
                    .debug_selector(|| "tab-compare-table".to_owned())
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
                    .child(dual_column_headers())
                    .child(list_area),
            )
            .child(self.render_inspector(cx))
            .into_any_element()
    }

    fn filter_chip(
        &self,
        id: &'static str,
        filter: ResultFilter,
        glyph: &'static str,
        label: String,
        tint: Option<gpui::Rgba>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.filter == filter;
        div()
            .id(id)
            .a11y_toggle(label.clone(), on)
            .h(theme::h_ctl_sm())
            .px(theme::s_8())
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_4())
            .rounded(theme::r_8())
            .cursor_pointer()
            .text_size(theme::fs_12())
            .when(on, |d| {
                d.bg(tint.map_or_else(theme::signal_wash, theme::diff_wash))
                    .font_weight(theme::FW_STRONG)
                    .text_color(tint.unwrap_or_else(theme::text))
            })
            .when(!on, |d| {
                d.bg(theme::wash())
                    .text_color(theme::text_muted())
                    .hover(|s| s.bg(theme::wash_strong()))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.set_filter(filter, cx);
            }))
            .child(
                div()
                    .font_weight(theme::FW_STRONG)
                    .text_color(tint.unwrap_or_else(theme::text_muted))
                    .child(glyph),
            )
            .child(label)
            .into_any_element()
    }
}

impl Render for TabCompareResultDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = t!("tab_compare.result_title").into_owned();
        let left_path = self.left.path.display().to_string();
        let right_path = self.right.path.display().to_string();
        let visible = self.visible_indices();

        let viewport = window.viewport_size();
        let modal_w = (viewport.width - theme::s_32() * 2.)
            .min(theme::scaled_px(1180.))
            .max(theme::scaled_px(640.));
        let modal_h = (viewport.height - theme::s_32() * 2.)
            .min(theme::scaled_px(820.))
            .max(theme::scaled_px(480.));

        let is_running = matches!(self.stage, CompareStage::Running(_));
        let is_failed = matches!(self.stage, CompareStage::Failed(_));
        let is_complete = matches!(self.stage, CompareStage::Complete(_));

        let footer_summary = match &self.stage {
            CompareStage::Complete(outcome) => Some(summary_line(&outcome.summary)),
            _ => None,
        };

        let body: AnyElement = match &self.stage {
            CompareStage::Running(pg) => Self::render_running(pg),
            CompareStage::Failed(err) => failed_banner(err),
            CompareStage::Complete(outcome) => self.render_complete(outcome, &visible, cx),
        };

        let panel = div()
            .id("tab-compare-result")
            .a11y(gpui::Role::Dialog, title.clone())
            .key_context(RESULT_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ResultUp, _, cx| this.move_selection(false, cx)))
            .on_action(cx.listener(|this, _: &ResultDown, _, cx| this.move_selection(true, cx)))
            .on_action(cx.listener(|this, _: &ResultClose, _, cx| this.close(cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(modal_w)
            .when(is_complete, |d| d.h(modal_h))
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
            .child(modal_header(
                title,
                "tab-compare-result-x",
                cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx)),
            ))
            .child(dual_path_bar(
                &self.left.title,
                &left_path,
                &self.right.title,
                &right_path,
            ))
            .child(body)
            .child(render_footer(
                footer_summary,
                is_running,
                is_failed,
                cx.listener(|this, _: &ClickEvent, _, cx| this.start_run(false, cx)),
                cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx)),
            ));

        div()
            .id("tab-compare-result-veil")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close(cx)),
            )
            .child(panel)
            .with_animation(
                "tab-compare-result-appear",
                crate::motion::enter(),
                |el, t| crate::motion::slide_in(el, t, 0., 0.),
            )
    }
}

fn summary_line(s: &arke_core::tab_compare::TabCompareSummary) -> (String, bool) {
    let all_same = s.total > 0
        && s.differs == 0
        && s.only_left == 0
        && s.only_right == 0
        && s.skipped_cloud == 0
        && s.unreadable == 0;
    let text = if s.total == 0 {
        t!("tab_compare.empty").into_owned()
    } else if all_same {
        t!("tab_compare.all_same", count = s.same).into_owned()
    } else {
        t!(
            "tab_compare.summary",
            total = s.total,
            same = s.same,
            differs = s.differs,
            only_left = s.only_left,
            only_right = s.only_right
        )
        .into_owned()
    };
    (text, all_same)
}

fn failed_banner(err: &str) -> AnyElement {
    div()
        .p(theme::s_16())
        .rounded(theme::r_8())
        .bg(theme::danger_surface())
        .flex()
        .items_center()
        .gap(theme::s_12())
        .child(
            svg()
                .path(Icon::Info.path())
                .size(theme::icon_lg())
                .flex_none()
                .text_color(theme::danger()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(theme::text())
                .child(t!("tab_compare.failed", error = err).into_owned()),
        )
        .into_any_element()
}

fn dual_path_bar(
    left_title: &str,
    left_path: &str,
    right_title: &str,
    right_path: &str,
) -> AnyElement {
    div()
        .w_full()
        .pr(theme::s_12())
        .flex()
        .items_center()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(side_path_pill(left_title, left_path))
        .child(
            div()
                .w(theme::scaled_px(GUTTER_W))
                .flex_none()
                .text_center()
                .text_color(theme::text_subtle())
                .child("↔"),
        )
        .child(side_path_pill(right_title, right_path))
        .into_any_element()
}

fn dual_column_headers() -> AnyElement {
    let side_hdr = || {
        div()
            .flex_1()
            .min_w_0()
            .px(theme::s_8())
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(div().w(theme::icon()).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(t!("tab_compare.col_name").into_owned()),
            )
            .child(
                div()
                    .w(theme::scaled_px(COL_SIZE_W))
                    .flex_none()
                    .text_right()
                    .child(t!("tab_compare.col_size").into_owned()),
            )
            .child(
                div()
                    .w(theme::scaled_px(COL_DATE_W))
                    .flex_none()
                    .text_right()
                    .child(t!("tab_compare.col_modified").into_owned()),
            )
    };
    div()
        .w_full()
        .h(theme::h_ctl_sm())
        .pr(theme::s_12())
        .flex()
        .flex_none()
        .items_center()
        .bg(theme::wash())
        .border_b_1()
        .border_color(theme::line())
        .text_size(theme::fs_12())
        .font_weight(theme::FW_STRONG)
        .text_color(theme::text_subtle())
        .child(side_hdr())
        .child(
            div()
                .w(theme::scaled_px(GUTTER_W))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .border_x_1()
                .border_color(theme::line())
                .child("·"),
        )
        .child(side_hdr())
        .into_any_element()
}

fn render_footer(
    summary: Option<(String, bool)>,
    is_running: bool,
    is_failed: bool,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(theme::s_12())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme::fs_12())
                .when_some(summary, |d, (text, all_same)| {
                    d.text_color(if all_same {
                        theme::synced()
                    } else {
                        theme::text_muted()
                    })
                    .child(text)
                }),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(theme::s_8())
                .when(!is_running && is_failed, |d| {
                    d.child(secondary_button(
                        "tab-compare-recompare",
                        t!("tab_compare.retry").into_owned(),
                        on_retry,
                    ))
                })
                .child(primary_button(
                    "tab-compare-close",
                    if is_running {
                        t!("tab_compare.cancel")
                    } else {
                        t!("tab_compare.close")
                    }
                    .into_owned(),
                    on_close,
                )),
        )
        .into_any_element()
}

fn toolbar_action_button(
    id: &'static str,
    glyph: &'static str,
    label: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .a11y_button(label.clone())
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .flex_none()
        .items_center()
        .gap(theme::s_4())
        .rounded(theme::r_8())
        .border_1()
        .border_color(theme::line())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .hover(|s| s.bg(theme::wash()).text_color(theme::text()))
        .on_click(on_click)
        .child(glyph)
        .child(label)
        .into_any_element()
}

fn toolbar_icon_button(
    id: &'static str,
    icon: Icon,
    label: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .a11y_button(label.clone())
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .flex_none()
        .items_center()
        .gap(theme::s_4())
        .rounded(theme::r_8())
        .border_1()
        .border_color(theme::line())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .hover(|s| s.bg(theme::wash()).text_color(theme::text()))
        .on_click(on_click)
        .child(
            svg()
                .path(icon.path())
                .size(theme::icon_sm())
                .text_color(theme::text_muted()),
        )
        .child(label)
        .into_any_element()
}

/// Safe progress ratio in `0.0..=1.0`, avoiding `0 / 0` `NaN` when nothing needs hashing.
fn progress_fraction(pg: &CompareProgress) -> f32 {
    if pg.total_bytes > 0 {
        (pg.done_bytes as f32 / pg.total_bytes as f32).clamp(0., 1.)
    } else if pg.total_files > 0 {
        (pg.done_files as f32 / pg.total_files as f32).clamp(0., 1.)
    } else {
        1.
    }
}

fn gutter_symbol(status: &TabFileStatus) -> (&'static str, gpui::Rgba, String) {
    match status {
        TabFileStatus::Same => (
            "=",
            theme::synced(),
            t!("tab_compare.status_same").into_owned(),
        ),
        TabFileStatus::Differs(DiffReason::SizeMismatch) => (
            "≠",
            theme::diff_changed(),
            t!("tab_compare.status_size_differs").into_owned(),
        ),
        TabFileStatus::Differs(DiffReason::HashMismatch) => (
            "≠",
            theme::diff_changed(),
            t!("tab_compare.status_differs").into_owned(),
        ),
        TabFileStatus::OnlyLeft => (
            "◀",
            theme::diff_unique(),
            t!("tab_compare.status_only_left").into_owned(),
        ),
        TabFileStatus::OnlyRight => (
            "▶",
            theme::diff_unique(),
            t!("tab_compare.status_only_right").into_owned(),
        ),
        TabFileStatus::CloudPlaceholder => (
            "☁",
            theme::text_muted(),
            t!("tab_compare.status_cloud").into_owned(),
        ),
        TabFileStatus::Unreadable(_) => (
            "!",
            theme::danger(),
            t!("tab_compare.status_error").into_owned(),
        ),
    }
}

fn status_badge(status: &TabFileStatus) -> (String, gpui::Rgba) {
    match status {
        TabFileStatus::Same => (t!("tab_compare.status_same").into_owned(), theme::synced()),
        TabFileStatus::Differs(DiffReason::SizeMismatch) => (
            t!("tab_compare.status_size_differs").into_owned(),
            theme::diff_changed(),
        ),
        TabFileStatus::Differs(DiffReason::HashMismatch) => (
            t!("tab_compare.status_differs").into_owned(),
            theme::diff_changed(),
        ),
        TabFileStatus::OnlyLeft => (
            t!("tab_compare.status_only_left").into_owned(),
            theme::diff_unique(),
        ),
        TabFileStatus::OnlyRight => (
            t!("tab_compare.status_only_right").into_owned(),
            theme::diff_unique(),
        ),
        TabFileStatus::CloudPlaceholder => (
            t!("tab_compare.status_cloud").into_owned(),
            theme::text_muted(),
        ),
        TabFileStatus::Unreadable(_) => {
            (t!("tab_compare.status_error").into_owned(), theme::danger())
        }
    }
}

fn status_pill(text: String, color: gpui::Rgba) -> AnyElement {
    div()
        .flex_none()
        .px(theme::s_6())
        .py(theme::s_2())
        .rounded(theme::r_4())
        .bg(theme::diff_wash(color))
        .text_size(theme::fs_11())
        .font_weight(theme::FW_STRONG)
        .text_color(color)
        .child(text)
        .into_any_element()
}

fn format_pair_sizes(row: &ComparedFile) -> String {
    match (row.left_size, row.right_size) {
        (Some(l), Some(r)) if l == r => format_size(l),
        (Some(l), Some(r)) => format!("{} ↔ {}", format_size(l), format_size(r)),
        (Some(l), None) => format_size(l),
        (None, Some(r)) => format_size(r),
        (None, None) => String::new(),
    }
}

fn side_path_pill(title: &str, path: &str) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .px(theme::s_8())
        .py(theme::s_4())
        .rounded(theme::r_8())
        .bg(theme::wash())
        .flex()
        .items_center()
        .gap(theme::s_6())
        .child(kind_icon(FileKind::Folder, theme::icon_sm()))
        .child(
            div()
                .flex_none()
                .font_weight(theme::FW_STRONG)
                .text_color(theme::text())
                .child(title.to_owned()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_start()
                .text_color(theme::text_subtle())
                .child(path.to_owned()),
        )
        .into_any_element()
}

fn inspector_frame(content: AnyElement) -> AnyElement {
    div()
        .flex_none()
        .p(theme::s_12())
        .rounded(theme::r_8())
        .border_1()
        .border_color(theme::line())
        .bg(theme::card())
        .child(content)
        .into_any_element()
}

fn modal_header(
    title: String,
    close_id: &'static str,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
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
                        .path(Icon::Compare.path())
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
        .child(close_icon_button(
            close_id,
            t!("tab_compare.close"),
            on_close,
        ))
        .into_any_element()
}

fn close_icon_button(
    id: &'static str,
    label: impl std::fmt::Display,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = label.to_string();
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
                .path(Icon::Close.path())
                .size(theme::icon())
                .text_color(theme::text_muted()),
        )
        .into_any_element()
}

fn primary_button(
    id: &'static str,
    label: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .a11y_button(label.clone())
        .h(theme::h_ctl())
        .px(theme::s_16())
        .flex()
        .flex_none()
        .items_center()
        .rounded(theme::r_8())
        .cursor_pointer()
        .bg(theme::signal())
        .text_color(theme::on_signal())
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

fn secondary_button(
    id: &'static str,
    label: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .a11y_button(label.clone())
        .h(theme::h_ctl())
        .px(theme::s_16())
        .flex()
        .flex_none()
        .items_center()
        .rounded(theme::r_8())
        .border_1()
        .border_color(theme::line_strong())
        .cursor_pointer()
        .text_color(theme::text())
        .hover(|s| s.bg(theme::wash()))
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

impl Workspace {
    /// Returns the comparable folder source for tab `ix`, or `None` if the tab is a special page
    /// (Home, Settings, Recycle Bin, What's New), search results, or has no path yet.
    pub(super) fn tab_compare_source(&self, ix: usize, cx: &App) -> Option<TabCompareSource> {
        let tab = self.tabs.get(ix)?;
        let view = tab.view();
        if self.page_title(view.entity_id()).is_some() {
            return None;
        }
        let explorer = view.read(cx);
        if explorer.search_mode {
            return None;
        }
        let path = explorer.display_path().map(Path::to_path_buf)?;
        let entries = explorer
            .model
            .as_ref()
            .filter(|m| m.complete)
            .map(|m| Arc::clone(&m.entries));
        Some(TabCompareSource {
            title: explorer.tab_title().to_string(),
            path,
            entries,
        })
    }

    /// Whether tab `ix` can be compared with at least one other open folder tab.
    pub(super) fn can_compare_tab(&self, ix: usize, cx: &App) -> bool {
        self.tab_compare_source(ix, cx).is_some()
            && (0..self.tabs.len()).any(|j| j != ix && self.tab_compare_source(j, cx).is_some())
    }

    /// Opens [`TabComparePicker`] for tab `source_ix`.
    pub(super) fn open_tab_compare_picker(
        &mut self,
        source_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.tab_compare_source(source_ix, cx) else {
            return;
        };
        let candidates: Vec<TabCandidate> = (0..self.tabs.len())
            .filter(|&j| j != source_ix)
            .filter_map(|j| {
                let cand = self.tab_compare_source(j, cx)?;
                let same_folder = crate::explorer::same_folder(&source.path, &cand.path);
                Some(TabCandidate {
                    source: cand,
                    is_active: j == self.active,
                    same_folder,
                })
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        let source_for_run = source.clone();
        let picker = cx.new(|cx| TabComparePicker::new(source, candidates, window, cx));
        let sub = cx.subscribe_in(&picker, window, move |this, _, event, window, cx| {
            this.tab_compare_picker = None;
            match event {
                PickerEvent::Chosen(target) => {
                    this.start_tab_comparison(source_for_run.clone(), target.clone(), window, cx);
                }
                PickerEvent::Closed => {
                    this.focus_active(window, cx);
                }
            }
            cx.notify();
        });
        self.tab_compare_picker = Some((picker, sub));
        cx.notify();
    }

    fn start_tab_comparison(
        &mut self,
        left: TabCompareSource,
        right: TabCompareSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fs = Arc::clone(&self.services.fs);
        let shell = Arc::clone(&self.services.shell);
        let show_hidden = SettingsStore::global(cx).read(cx).settings.show_hidden;
        let dialog = cx
            .new(|cx| TabCompareResultDialog::new(left, right, fs, shell, show_hidden, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |this, _, event, window, cx| {
            match event {
                ResultEvent::Closed => {
                    this.tab_compare_result = None;
                    this.focus_active(window, cx);
                }
            }
            cx.notify();
        });
        self.tab_compare_result = Some((dialog, sub));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn tab_compare_picker_for_test(&self) -> Option<Entity<TabComparePicker>> {
        self.tab_compare_picker.as_ref().map(|(p, _)| p.clone())
    }

    #[cfg(test)]
    pub(crate) fn tab_compare_result_for_test(&self) -> Option<Entity<TabCompareResultDialog>> {
        self.tab_compare_result.as_ref().map(|(d, _)| d.clone())
    }
}
