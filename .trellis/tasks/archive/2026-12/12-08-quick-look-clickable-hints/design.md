# Design — Quick Look 底部提示可点击

## Shape of the change

All of it sits in `crates/app/src/explorer_preview.rs` (module `explorer::preview`), plus locale
entries and one changeset. No action/registration change in `explorer.rs`: the click reuses the
functions the keys already call, so there is one code path per action, not two.

### 1. A hint is a value, not a closure

Add next to `key_cap` (`:6351`):

```rust
/// One clickable key hint in Quick Look's footer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LookHint {
    PrevItem,
    NextItem,
    Play,
    SeekBack,
    SeekForward,
    PagePrev,
    PageNext,
    Open,
    Close,
}

impl LookHint {
    /// The element id and the `ql-hint-*` test selector.
    fn slug(self) -> &'static str;      // "prev" | "next" | "play" | "seek-back" | … | "close"
    /// The key cap drawn on the left of the hint.
    fn key(self) -> &'static str;       // "↑" "↓" "P" "←" "←" "Enter" "Esc"
    /// The verb, from the locales.
    fn label(self) -> SharedString;     // t!("preview.ql_hint_prev") … t!("menu.open")
    /// Whether this hint can act right now (the same guard the key has).
    fn enabled(self, index: Option<usize>, total: usize) -> bool;
}
```

`enabled` mirrors the existing guards: `PrevItem` = `index.is_some_and(|i| i > 0)` (the same
expression the `ql-prev-item` button already uses at `:5940`), `NextItem` = `index.is_some_and(|i|
i + 1 < total)`, everything else `true` while it is drawn.

### 2. One builder draws every hint

Replace the `hint` closure (`:5896`) with:

```rust
/// A footer hint as a button: key cap, verb, and the action its key does.
fn hint_button(hint: LookHint, enabled: bool, cx: &mut Context<Explorer>) -> impl IntoElement
```

- id `format!("ql-hint-{}", hint.slug())` + `.debug_selector(|| id)`.
- `.a11y_button(SharedString::from(format!("{} ({})", hint.label(), hint.key())))` and
  `.a11y_disabled(!enabled)` — the same naming the existing `ghost_button_turned` uses
  (`explorer_view.rs:2991-2992`), so `every_control_is_named` stays green and a disabled hint is
  announced as disabled.
- `.h(theme::h_ctl_sm()).px(theme::s_4()).rounded(theme::r_4()).gap(theme::s_4())`, key cap then
  label with `.ml(theme::s_2())` — the spacing the old closure used, so the look only tightens to a
  hoverable chip.
- enabled: `.cursor_pointer().hover(|s| s.bg(theme::wash_strong()).text_color(theme::text()))` and
  `.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.look_hint(hint, cx)))`.
- disabled: `.text_color(theme::text_disabled())`, no hover, no listener.

No `toolbar_button`/`ToolbarStop` here: that machinery belongs to the pane toolbar row's keyboard
ring, and this row has none. Plain `on_click` is what `ghost_button_turned` already uses in this
very footer, and the card's own `.on_click(cx.stop_propagation())` (`:4420`) keeps the click from
reaching the veil.

### 3. Dispatch

```rust
fn look_hint(&mut self, hint: LookHint, cx: &mut Context<Self>)
```

| hint | call |
| --- | --- |
| `PrevItem` / `NextItem` | `look_step(false / true, cx)` (`:5993`) |
| `Open` | `look_open(cx)` (`:5975`) |
| `Close` | `close_quick_look(cx)` (`:2860`) |
| `Play` | `toggle_video_playback(cx)` (`:2098`) |
| `SeekBack` / `SeekForward` | `seek_quick_look_video(-5_000 / 5_000, cx)` (`:2187`) |
| `PagePrev` / `PageNext` | `turn_pdf_page(PageTurn::Prev / Next, cx)` (`:3100`) |

Why not synthetic keys: the key path goes through `on_list_key_down`/`escape`, which also handles
typeahead, the rate menu and mode unwinding that cannot apply to a footer button, and a synthetic
`KeyDown` would need a focused window and would blur the list. Calling the same functions the keys
call gives identical behavior with no focus games (R3).

### 4. Fitting the row (R5, D2)

`quick_look_footer` gains `window: &Window` (its caller `render_quick_look` already has it,
`:4382`/`:4428`) and measures instead of guessing:

```rust
fn hint_w(window: &Window, hint: LookHint) -> Pixels;  // cap + s_4 + s_2 + label + 2*s_4
fn cap_w(window: &Window, key: &str) -> Pixels;        // (text + 2*s_4 + hairline).max(s_16)
fn look_hints_right_w() -> Pixels;                     // h_ctl*2 + 56 + s_2*2 (the step cluster)
```

with text through `super::top_bar::text_width` (`explorer_topbar.rs:647`; `pub(super)` is visible
from this submodule). Text shaping is cached by the text system per (text, font, size), so a
repaint — video playback paints often — is a lookup, not a re-shape.

Order and rules:

- base: `PrevItem`, `NextItem`, `Open`, `Close`;
- then, subject to room: `Play`, `SeekBack`, `SeekForward` for a video, or `PagePrev`, `PageNext`
  for a multi-page PDF/slides (the `video`/`pages` flags computed at `:5889-5895` stay);
- `available = width - s_16 (pl) - s_8 (pr) - look_hints_right_w() - s_16` (breathing space before
  the cluster);
- hints are grouped as before: one row per logical group (pair or single), `.gap(s_2())` inside a
  group, `.gap(s_8())` between groups — the old look, now with independently clickable halves;
- base must fit (`look_hints_min_w()` still gates the row), and each extra is added only while the
  running width plus gap fits. If even the base does not fit (a very long translation), the row is
  omitted exactly as today — never clipped.

The row is `flex_none` inside the footer, which keeps `flex_1()` spacer then the step cluster; the
step cluster keeps its measured widths, so AC5's "hints stop left of the position" holds by
construction.

## Locales (`crates/app/locales/app.yml`)

Reused: `preview.ql_key_play` (play/pause verb), `menu.open`, `toast.close`.

New (four, in all seven languages):

| key | en | zh-CN |
| --- | --- | --- |
| `preview.ql_hint_prev` | Previous | 上一个 |
| `preview.ql_hint_next` | Next | 下一个 |
| `preview.ql_hint_seek_back` | Back 5 seconds | 快退 5 秒 |
| `preview.ql_hint_seek_forward` | Forward 5 seconds | 快进 5 秒 |

Pages reuse the existing `preview.prev_page` / `preview.next_page` verbs.

Obsolete after this change — confirm with a repo-wide grep, then delete from all seven blocks:
`preview.ql_key_move`, `preview.ql_key_pages`, `preview.ql_key_seek`.

## Tests

- `tests_quick_look.rs`, `footer_hints_step_open_and_close`: image folder with three files; click
  `ql-hint-next` (cursor and preview advance), `ql-hint-prev` (back), `ql-hint-close` (card gone),
  reopen, `ql-hint-open` (card gone, expected open happens). Covers AC1, AC2, AC4.
- `tests_quick_look.rs`, `footer_hint_prev_disabled_at_first_item`: click on the dimmed hint leaves
  the preview unchanged, and `ql-hint-next` still works afterwards. Covers AC2.
- `tests_preview_video.rs`, `footer_hints_play_and_seek`: `ql-hint-play` toggles pause,
  `ql-hint-seek-forward` / `-back` move the reported position by ±5 s. Covers AC3.
- `tests_quick_look.rs`, `footer_hints_turn_pages`: two-page PDF; `ql-hint-page-next` shows page 2,
  `ql-hint-page-prev` returns. Covers AC3.
- `tests_quick_look.rs`, `footer_hints_fit_beside_position`: at the narrowest hint-showing card the
  four base hints exist and the rightmost hint's bounds end before the position's left edge; a
  narrower card draws no `ql-hint-*`. Covers AC5.
- Untouched assertions that must keep passing: `tests_preview_video.rs:2238/2251` (`ql-footer`
  absent in theater, present after), `tests.rs:7121/7129` and `tests_network_browsing.rs:414`
  (`ql-next-item`), `tests::ui_text_comes_from_locales`, `tests::ui_code_uses_theme_tokens`,
  `tests_a11y.rs::every_control_is_named`.

## Risks

- **Long translations:** German/Portuguese verbs are the widest; the measured fit drops extras
  first and the whole row last, so no language clips. The fit test runs with the English default;
  worth a manual look in `de` (the widest) after implementing.
- **Footer width contract:** `look_hints_min_w()` still gates the row and sizes the portrait card,
  so raising the base width requirement implicitly (measurement) must never make the portrait card
  too narrow for the base four; AC5 pins it.
- **Repaint cost:** measurement runs per render; text shaping is cached, and the row is at most nine
  short strings.
- **Hover on the card's `.on_hover`:** the footer sits inside the card whose hover drives video
  control fading (`:4422`); hint hover is a child hover and does not alter that state.