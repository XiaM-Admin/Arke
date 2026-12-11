//! The "Compress Excel" options panel: a level (lossless, balanced or extreme) plus the picture
//! parameters it fills in, handed back to the explorer that compresses the workbook in place.
//!
//! The engine knows three knobs (trimming, type optimisation and the picture cleanup) plus the
//! hidden sheets; the panel only decides which values to send. Nothing here touches a file: the
//! Submit event goes to the pane that right-clicked the workbook, which runs the job in the
//! background (`explorer_menu::start_compress_excel`).

use arke_core::excel_compress::{ExcelImageOptions, ExcelTrim};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, Role, SharedString, Window, div, prelude::*,
};
use rust_i18n::t;

use crate::a11y::A11yExt as _;
use crate::theme::{self, UiFont as _};

/// The picture widths the panel offers, in pixels.
const WIDTHS: [u32; 4] = [640, 800, 1200, 1920];

/// The JPEG qualities the panel offers.
const QUALITIES: [u8; 3] = [72, 85, 92];

/// A preset. The dialog holds `Option<ExcelTier>`: `None` is what a hand-changed parameter makes
/// of the level, shown as "Custom".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExcelTier {
    /// Trim the tail only; leave cells and pictures alone.
    Lossless,
    /// Trim the tail, optimise number-like text, recompress pictures (800 px, quality 85).
    Balanced,
    /// Drop every empty row and column, optimise, recompress harder (640 px, quality 72, JPEG).
    Extreme,
}

/// What the panel hands to the explorer: the engine options without the cancel token and the
/// progress callback, which the background job supplies.
#[derive(Clone)]
pub(crate) struct ExcelChoice {
    pub trim: ExcelTrim,
    pub optimize_types: bool,
    pub keep_hidden: bool,
    pub image: Option<ExcelImageOptions>,
}

/// What the dialog tells the workspace.
pub(crate) enum CompressExcelEvent {
    /// Compress the workbook with these options.
    Submit(ExcelChoice),
    /// Cancelled or closed: no file changes.
    Closed,
}

/// The modality of one workbook: the level and the picture parameters, all localized.
#[allow(
    clippy::struct_excessive_bools,
    reason = "the options are independent on/off flags, not a state machine"
)]
pub(crate) struct CompressExcelDialog {
    /// The workbook's file name, under the title.
    name: String,
    /// The chosen preset; `None` once a picture parameter was changed by hand.
    tier: Option<ExcelTier>,
    /// The values the level expanded to, kept directly so a custom level sends what is shown.
    trim: ExcelTrim,
    optimize_types: bool,
    /// Whether pictures are recompressed; the picture controls are inert while this is off.
    image_on: bool,
    width: u32,
    quality: u8,
    png_to_jpeg: bool,
    keep_hidden: bool,
    focus: FocusHandle,
}

impl EventEmitter<CompressExcelEvent> for CompressExcelDialog {}

impl Focusable for CompressExcelDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CompressExcelDialog {
    pub(crate) fn new(name: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            name,
            tier: Some(ExcelTier::Balanced),
            trim: ExcelTrim::TailOnly,
            optimize_types: true,
            image_on: true,
            width: 800,
            quality: 85,
            png_to_jpeg: false,
            keep_hidden: true,
            focus,
        }
    }

    /// A level click: the preset writes its values into the state, so the picture controls show
    /// what the job will use.
    fn set_tier(&mut self, tier: ExcelTier, cx: &mut Context<Self>) {
        self.tier = Some(tier);
        match tier {
            ExcelTier::Lossless => {
                self.trim = ExcelTrim::TailOnly;
                self.optimize_types = false;
                self.image_on = false;
            }
            ExcelTier::Balanced => {
                self.trim = ExcelTrim::TailOnly;
                self.optimize_types = true;
                self.image_on = true;
                self.width = 800;
                self.quality = 85;
                self.png_to_jpeg = false;
            }
            ExcelTier::Extreme => {
                self.trim = ExcelTrim::AllEmpty;
                self.optimize_types = true;
                self.image_on = true;
                self.width = 640;
                self.quality = 72;
                self.png_to_jpeg = true;
            }
        }
        cx.notify();
    }

    /// A hand-changed picture parameter keeps its value and makes the level custom.
    fn set_width(&mut self, width: u32, cx: &mut Context<Self>) {
        self.width = width;
        self.tier = None;
        cx.notify();
    }

    fn set_quality(&mut self, quality: u8, cx: &mut Context<Self>) {
        self.quality = quality;
        self.tier = None;
        cx.notify();
    }

    fn toggle_png(&mut self, cx: &mut Context<Self>) {
        self.png_to_jpeg = !self.png_to_jpeg;
        self.tier = None;
        cx.notify();
    }

    /// Keeping hidden sheets is a safety choice of its own, not a level parameter.
    fn toggle_keep_hidden(&mut self, cx: &mut Context<Self>) {
        self.keep_hidden = !self.keep_hidden;
        cx.notify();
    }

    /// The options the buttons send.
    fn choice(&self) -> ExcelChoice {
        ExcelChoice {
            trim: self.trim,
            optimize_types: self.optimize_types,
            keep_hidden: self.keep_hidden,
            image: self.image_on.then_some(ExcelImageOptions {
                max_width: self.width,
                jpeg_quality: self.quality,
                png_to_jpeg: self.png_to_jpeg,
            }),
        }
    }

    /// The start button: the choice goes to the pane, and the dialog closes with it (nothing is
    /// awaited here).
    fn submit(&mut self, cx: &mut Context<Self>) {
        cx.emit(CompressExcelEvent::Submit(self.choice()));
    }

    /// Esc, the veil and the cancel button.
    fn close(cx: &mut Context<Self>) {
        cx.emit(CompressExcelEvent::Closed);
    }
}

/// What the window tests drive, through the same paths the controls use, not a parallel copy.
#[cfg(test)]
impl CompressExcelDialog {
    pub(crate) fn set_tier_for_test(&mut self, tier: ExcelTier, cx: &mut Context<Self>) {
        self.set_tier(tier, cx);
    }

    pub(crate) fn set_width_for_test(&mut self, width: u32, cx: &mut Context<Self>) {
        self.set_width(width, cx);
    }

    pub(crate) fn set_quality_for_test(&mut self, quality: u8, cx: &mut Context<Self>) {
        self.set_quality(quality, cx);
    }

    pub(crate) fn toggle_png_for_test(&mut self, cx: &mut Context<Self>) {
        self.toggle_png(cx);
    }

    pub(crate) fn toggle_keep_hidden_for_test(&mut self, cx: &mut Context<Self>) {
        self.toggle_keep_hidden(cx);
    }

    pub(crate) fn submit_for_test(&mut self, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    pub(crate) fn choice_for_test(&self) -> ExcelChoice {
        self.choice()
    }

    /// The level shown, or `None` while the panel reads "Custom".
    pub(crate) fn tier_for_test(&self) -> Option<ExcelTier> {
        self.tier
    }
}

impl Render for CompressExcelDialog {
    #[allow(
        clippy::too_many_lines,
        reason = "the panel's whole layout, top to bottom"
    )]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = t!("excel.title").into_owned();
        let tier = self.tier;
        let image_on = self.image_on;
        let (width, quality, png) = (self.width, self.quality, self.png_to_jpeg);
        let keep_hidden = self.keep_hidden;
        let focus = self.focus.clone();

        let tiers = [
            (ExcelTier::Lossless, t!("excel.tier_lossless").into_owned()),
            (ExcelTier::Balanced, t!("excel.tier_balanced").into_owned()),
            (ExcelTier::Extreme, t!("excel.tier_extreme").into_owned()),
        ];
        // The first chip takes the dialog's focus, so keys (Esc) and access names land on the
        // first choice the user would make.
        let tier_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s_8())
            .children(
                tiers
                    .into_iter()
                    .enumerate()
                    .map(|(index, (level, label))| {
                        let chip = chip(
                            ("compress-excel-tier", index),
                            label,
                            tier == Some(level),
                            true,
                            cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_tier(level, cx);
                            }),
                        );
                        if index == 0 {
                            chip.track_focus(&focus).into_any_element()
                        } else {
                            chip.into_any_element()
                        }
                    }),
            )
            .when(tier.is_none(), |d| {
                d.child(chip(
                    "compress-excel-tier-custom",
                    t!("excel.tier_custom").into_owned(),
                    true,
                    true,
                    |_, _, _| {},
                ))
            });

        let widths = WIDTHS.into_iter().enumerate().map(|(index, value)| {
            chip(
                ("compress-excel-width", index),
                value.to_string(),
                width == value,
                image_on,
                cx.listener(move |this, _: &ClickEvent, _, cx| this.set_width(value, cx)),
            )
            .into_any_element()
        });
        let qualities = QUALITIES.into_iter().enumerate().map(|(index, value)| {
            chip(
                ("compress-excel-quality", index),
                value.to_string(),
                quality == value,
                image_on,
                cx.listener(move |this, _: &ClickEvent, _, cx| this.set_quality(value, cx)),
            )
            .into_any_element()
        });

        let panel = div()
            .id("compress-excel")
            .a11y(Role::Dialog, title.clone())
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    Self::close(cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(theme::scaled_px(460.))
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
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .child(
                        div()
                            .text_size(theme::fs_15())
                            .font_weight(theme::FW_STRONG)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_muted())
                            .child(self.name.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_8())
                    .child(caption(t!("excel.tier").into_owned()))
                    .child(tier_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_8())
                    // A lossless run leaves pictures alone: the controls still show the values a
                    // level switch would restore, dimmed and inert.
                    .when(!image_on, |d| d.opacity(0.6))
                    .child(caption(t!("excel.max_width").into_owned()))
                    .child(div().flex().flex_wrap().gap(theme::s_8()).children(widths))
                    .child(caption(t!("excel.quality").into_owned()))
                    .child(div().flex().flex_wrap().gap(theme::s_8()).children(qualities))
                    .child(chip(
                        "compress-excel-png",
                        t!("excel.png_to_jpeg").into_owned(),
                        png,
                        image_on,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_png(cx)),
                    )),
            )
            .child(chip(
                "compress-excel-keep-hidden",
                t!("excel.keep_hidden").into_owned(),
                keep_hidden,
                true,
                cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_keep_hidden(cx)),
            ))
            .child(
                div()
                    .pt(theme::s_4())
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme::s_8())
                    .child(text_button(
                        "compress-excel-cancel",
                        t!("excel.close").into_owned(),
                        cx.listener(|_, _: &ClickEvent, _, cx| Self::close(cx)),
                    ))
                    .child(primary_button(
                        "compress-excel-start",
                        t!("excel.start").into_owned(),
                        cx.listener(|this, _: &ClickEvent, _, cx| this.submit(cx)),
                    )),
            );

        div()
            .id("compress-excel-veil")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| Self::close(cx)),
            )
            .child(panel)
    }
}

// ───────────────────────── Small elements ─────────────────────────

/// A pill that reads as pressed when `on`; with `enabled` false it greys out and takes no click.
fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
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
        .text_size(theme::fs_12())
        .when(on, |d| {
            d.bg(theme::signal_wash())
                .text_color(theme::signal())
                .font_weight(theme::FW_STRONG)
        })
        .when(!on, |d| d.bg(theme::wash()).text_color(theme::text_muted()))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(theme::wash_strong()))
                .on_click(on_click)
        })
        .when(!enabled, |d| {
            d.text_color(theme::text_disabled()).opacity(0.6)
        })
        .child(label)
}

/// The little label that names a group of chips.
fn caption(text: impl Into<SharedString>) -> AnyElement {
    div()
        .flex_none()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(text.into())
        .into_any_element()
}

fn text_button(
    id: &'static str,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = label.into();
    div()
        .id(id)
        // Names the button's bounds for the window tests (a no-op outside them).
        .debug_selector(move || id.to_owned())
        .a11y_button(label.clone())
        .h(theme::h_ctl())
        .px(theme::s_16())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(theme::r_8())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .bg(theme::wash())
        .text_color(theme::text())
        .border_1()
        .border_color(theme::line())
        .hover(|s| s.bg(theme::wash_strong()))
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

fn primary_button(
    id: &'static str,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = label.into();
    div()
        .id(id)
        .a11y_button(label.clone())
        .h(theme::h_ctl())
        .px(theme::s_16())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(theme::r_8())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .bg(theme::signal())
        .text_color(theme::on_signal())
        .hover(|s| s.bg(theme::signal_line()))
        .on_click(on_click)
        .child(label)
        .into_any_element()
}
