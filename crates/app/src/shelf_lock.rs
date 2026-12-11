//! The shelf's password (`shelf.rs` owns the hash and the session's lock): entering it to show the
//! items again, setting one, changing or removing it, and starting over when it is forgotten.
//!
//! One dialog serves all five: the title, the body and the fields follow the mode. Unlocking can
//! fail, so it stays open saying so with the entry cleared; the other modes close once the
//! workspace applied them. Like the archive password dialog, the password lives only in the
//! inputs: never logged, never saved, not copyable.

use gpui::{
    AnimationExt, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    KeyBinding, Subscription, Window, actions, div, prelude::*,
};
use rust_i18n::t;

use crate::a11y::A11yExt as _;
use crate::net_dialog::{button, field, label};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{self, UiFont as _};

actions!(shelf_lock, [ShelfLockCancel]);

const CONTEXT: &str = "ShelfLock";

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", ShelfLockCancel, Some(CONTEXT))]);
}

/// What the dialog is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShelfLockMode {
    /// Enter the saved password. `wrong` after one that didn't match; `busy` while one is being
    /// checked (the hash runs on a background thread).
    Unlock { wrong: bool, busy: bool },
    /// A first password, entered twice; the shelf locks at once.
    Set,
    /// A new password in place of the saved one, entered twice; the shelf stays open here.
    Change,
    /// Remove the password. A warning, no entry.
    Remove,
    /// Forgot the password: clear the items and the password. A warning, no entry.
    Reset,
}

impl ShelfLockMode {
    /// Whether the mode asks for the password itself.
    const fn asks_for_password(self) -> bool {
        matches!(self, Self::Unlock { .. } | Self::Set | Self::Change)
    }

    /// Whether the mode asks for it twice (the two must match).
    const fn asks_for_confirmation(self) -> bool {
        matches!(self, Self::Set | Self::Change)
    }

    const fn busy(self) -> bool {
        matches!(self, Self::Unlock { busy: true, .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShelfLockEvent {
    /// Check this against the saved password.
    Unlock(String),
    /// Make this the shelf's password and lock it.
    Set(String),
    /// Make this the shelf's password in place of the saved one.
    Change(String),
    /// The removal was confirmed.
    Remove,
    /// The reset was confirmed.
    Reset,
    /// Cancelled or closed.
    Closed,
}

pub(crate) struct ShelfLockDialog {
    mode: ShelfLockMode,
    /// The two entries differ (Set and Change).
    mismatch: bool,
    focus: FocusHandle,
    password: Entity<TextInput>,
    confirm: Option<Entity<TextInput>>,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<ShelfLockEvent> for ShelfLockDialog {}

impl Focusable for ShelfLockDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ShelfLockDialog {
    pub(crate) fn new(mode: ShelfLockMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_masked(true, cx);
            input
        });
        let mut inputs = vec![cx.subscribe_in(&password, window, Self::on_input)];
        let confirm = mode.asks_for_confirmation().then(|| {
            let confirm = cx.new(|cx| {
                let mut input = TextInput::new("", cx);
                input.set_masked(true, cx);
                input
            });
            inputs.push(cx.subscribe_in(&confirm, window, Self::on_input));
            confirm
        });
        window.focus(&password.focus_handle(cx), cx);
        Self {
            mode,
            mismatch: false,
            focus: cx.focus_handle(),
            password,
            confirm,
            _inputs: inputs,
        }
    }

    /// Enter submits and Esc cancels in either field; typing clears "wrong password" and a
    /// mismatch.
    fn on_input(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Confirm => self.submit(cx),
            InputEvent::Cancel => self.cancel(cx),
            InputEvent::Changed => {
                let cleared = std::mem::take(&mut self.mismatch);
                if matches!(self.mode, ShelfLockMode::Unlock { wrong: true, .. }) {
                    // Typing dismisses "wrong password"; what was typed stays.
                    self.set_wrong(false, cx);
                } else if cleared {
                    cx.notify();
                }
            }
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        // The check runs off the UI thread: a second Enter while it runs has nothing to add.
        if self.mode.busy() {
            return;
        }
        match self.mode {
            ShelfLockMode::Unlock { .. } => {
                let password = self.password.read(cx).text().to_owned();
                if password.is_empty() {
                    return;
                }
                self.clear_inputs(cx);
                self.set_busy(true, cx);
                cx.emit(ShelfLockEvent::Unlock(password));
            }
            ShelfLockMode::Set | ShelfLockMode::Change => {
                let password = self.password.read(cx).text().to_owned();
                let confirm = self
                    .confirm
                    .as_ref()
                    .map_or_default(|confirm| confirm.read(cx).text().to_owned());
                if password.is_empty() {
                    return;
                }
                if password != confirm {
                    self.mismatch = true;
                    cx.notify();
                    return;
                }
                self.clear_inputs(cx);
                if matches!(self.mode, ShelfLockMode::Set) {
                    cx.emit(ShelfLockEvent::Set(password));
                } else {
                    cx.emit(ShelfLockEvent::Change(password));
                }
            }
            ShelfLockMode::Remove => cx.emit(ShelfLockEvent::Remove),
            ShelfLockMode::Reset => cx.emit(ShelfLockEvent::Reset),
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.clear_inputs(cx);
        cx.emit(ShelfLockEvent::Closed);
    }

    /// The workspace applied what was asked (the new hash is saved, the check found the password):
    /// closes the same way a cancel does, so one place takes the dialog down and hands focus back.
    pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
    }

    /// The check came back wrong: say so. The entry was cleared when it was submitted, so the next
    /// one is typed into an empty field.
    pub(crate) fn set_wrong(&mut self, wrong: bool, cx: &mut Context<Self>) {
        if let ShelfLockMode::Unlock { .. } = self.mode {
            self.mode = ShelfLockMode::Unlock { wrong, busy: false };
            cx.notify();
        }
    }

    /// The password is being checked off the UI thread: the buttons wait meanwhile.
    pub(crate) fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if let ShelfLockMode::Unlock { wrong, .. } = self.mode {
            self.mode = ShelfLockMode::Unlock { wrong, busy };
            cx.notify();
        }
    }

    fn clear_inputs(&mut self, cx: &mut Context<Self>) {
        self.password.update(cx, |input, cx| input.set_text("", cx));
        if let Some(confirm) = &self.confirm {
            confirm.update(cx, |input, cx| input.set_text("", cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn type_for_test(&mut self, text: &str, cx: &mut Context<Self>) {
        self.password
            .update(cx, |input, cx| input.set_text(text.to_owned(), cx));
        if let Some(confirm) = &self.confirm {
            confirm.update(cx, |input, cx| input.set_text(text.to_owned(), cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn type_confirm_for_test(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(confirm) = &self.confirm {
            confirm.update(cx, |input, cx| input.set_text(text.to_owned(), cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn submit_for_test(&mut self, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    #[cfg(test)]
    pub(crate) const fn wrong_for_test(&self) -> bool {
        matches!(self.mode, ShelfLockMode::Unlock { wrong: true, .. })
    }

    #[cfg(test)]
    pub(crate) const fn mismatch_for_test(&self) -> bool {
        self.mismatch
    }
}

impl Render for ShelfLockDialog {
    #[allow(
        clippy::too_many_lines,
        reason = "One panel whose body follows the mode: title, warning, fields and buttons, kept as one chain"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.mode {
            ShelfLockMode::Unlock { .. } => t!("shelf_lock.title_unlock"),
            ShelfLockMode::Set => t!("shelf_lock.title_set"),
            ShelfLockMode::Change => t!("shelf_lock.title_change"),
            ShelfLockMode::Remove => t!("shelf_lock.title_remove"),
            ShelfLockMode::Reset => t!("shelf_lock.title_reset"),
        }
        .into_owned();
        let body = match self.mode {
            ShelfLockMode::Unlock { .. } => t!("shelf_lock.intro_unlock"),
            ShelfLockMode::Set => t!("shelf_lock.intro_set"),
            ShelfLockMode::Change => t!("shelf_lock.intro_change"),
            ShelfLockMode::Remove => t!("shelf_lock.remove_body"),
            ShelfLockMode::Reset => t!("shelf_lock.reset_body"),
        }
        .into_owned();
        let ok = match self.mode {
            ShelfLockMode::Unlock { .. } => t!("shelf_lock.unlock_ok"),
            ShelfLockMode::Set => t!("shelf_lock.set_ok"),
            ShelfLockMode::Change => t!("shelf_lock.change_ok"),
            ShelfLockMode::Remove => t!("shelf_lock.remove_ok"),
            ShelfLockMode::Reset => t!("shelf_lock.reset_ok"),
        }
        .into_owned();
        let busy = self.mode.busy();
        let password_row = self.mode.asks_for_password().then(|| {
            div()
                .flex()
                .flex_col()
                .gap(theme::s_4())
                .child(label(t!("net.password").into_owned()))
                .child(field(&self.password, window, cx))
        });
        let confirm_row = self.confirm.as_ref().map(|confirm| {
            div()
                .flex()
                .flex_col()
                .gap(theme::s_4())
                .child(label(t!("shelf_lock.confirm_label").into_owned()))
                .child(field(confirm, window, cx))
        });
        let error = if self.mismatch {
            Some(t!("shelf_lock.mismatch").into_owned())
        } else if matches!(self.mode, ShelfLockMode::Unlock { wrong: true, .. }) {
            Some(t!("shelf_lock.wrong").into_owned())
        } else {
            None
        };
        let panel = div()
            .id("shelf-lock")
            .a11y(gpui::Role::Dialog, title.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ShelfLockCancel, _, cx| this.cancel(cx)))
            // Clicks on the panel don't close it.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(theme::scaled_px(400.))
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
            .child(
                div()
                    .text_size(theme::fs_15())
                    .font_weight(theme::FW_STRONG)
                    .child(title),
            )
            .child(div().text_color(theme::text_muted()).child(body))
            .children(password_row)
            .children(confirm_row)
            .when_some(error, |d, error| {
                d.child(
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::danger())
                        .child(error),
                )
            })
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::end_label_scope())
            })
            .child(
                div()
                    .pt(theme::s_4())
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme::s_8())
                    .child(
                        button("shelf-lock-cancel", t!("confirm.cancel").into_owned(), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx))),
                    )
                    .child(
                        button("shelf-lock-ok", ok, true)
                            .when(busy, |d| d.opacity(0.6))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.submit(cx))),
                    ),
            );
        // Backdrop: clicking outside cancels, except for the tail of the double or triple click
        // that opened the dialog — that one would close it before it is read.
        let veil = div()
            .id("shelf-lock-veil")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    if event.click_count > 1 {
                        return;
                    }
                    this.cancel(cx);
                }),
            )
            .child(panel);
        veil.with_animation("shelf-lock-appear", crate::motion::enter(), |el, t| {
            crate::motion::slide_in(el, t, 0., 0.)
        })
        .into_any_element()
    }
}
