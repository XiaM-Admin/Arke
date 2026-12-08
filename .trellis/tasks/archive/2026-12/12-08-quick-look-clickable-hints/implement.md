# Implement — Quick Look 底部提示可点击

Repo: `C:\Users\14244\Desktop\Code\Arke` · scope: `crates/app` · package `arke-app` · branch `main`.

## 1. Locales first

`crates/app/locales/app.yml`: add `preview.ql_hint_prev`, `preview.ql_hint_next`,
`preview.ql_hint_seek_back`, `preview.ql_hint_seek_forward` to all seven blocks (en, zh-TW, zh-CN,
de, es, pt-BR, ja), next to the existing `preview.ql_key_*` keys. Chinese wording per PRD D1
(上一个 / 下一个 / 快退 5 秒 / 快进 5 秒); other languages translate the same short verbs.

Then delete `preview.ql_key_move`, `preview.ql_key_pages`, `preview.ql_key_seek` from every block
once nothing references them:

```powershell
Select-String -Path crates\app\src\*.rs -Pattern "ql_key_move|ql_key_pages|ql_key_seek"
```

```powershell
cargo xtask status
```

## 2. Hint model and builder

`crates/app/src/explorer_preview.rs`, beside `key_cap` (`:6351`):

- add `enum LookHint` with `slug` / `key` / `label` / `enabled` (design §1);
- add `hint_button(hint, enabled, cx)` (design §2): id + `ql-hint-*` debug selector, `a11y_button`
  with `"label (key)"`, `a11y_disabled`, `h_ctl_sm` / `px(s_4)` / `r_4`, hover wash + `text()`,
  `on_click` → `look_hint`;
- add `look_hint` dispatch (design §3 table).

`_` unused imports: `PageTurn` and `ClickEvent` are already in scope in this file.

## 3. Rewrite the footer row

`quick_look_footer` (`:5881`):

- take `window: &Window`; pass it from `render_quick_look` (`:4428`);
- drop the `hint` closure; compute `total`, `index`, `video`, `pages` as today;
- build the hint groups in order — pair(PrevItem, NextItem), video pair(Play) + pair(SeekBack,
  SeekForward) or page pair(PagePrev, PageNext), Open, Close — each group a flex row with
  `.gap(s_2())`, groups in a `.gap(s_8())` column-row;
- measure with `hint_w` / `cap_w` / `look_hints_right_w` (design §4) and keep the extras only while
  they fit inside `width - s_16 - s_8 - right_w - s_16`; if the base does not fit, draw no hints
  (same as today under `look_hints_min_w()`);
- keep `ql-footer`, the `flex_1()` spacer, the position, and the two `ghost_button_turned` step
  buttons exactly as they are (their selectors are asserted elsewhere).

## 4. Tests

Add the five tests from design §"Tests" to `tests_quick_look.rs` / `tests_preview_video.rs`, using
the existing fixtures (image folder, two-page PDF, short video) and the existing click helper style
(`tests.rs:7121`).

## 5. Verify

```powershell
cargo fmt
cargo test -p arke-app --lib quick_look
cargo test -p arke-app --lib preview_video
cargo test -p arke-app --lib ui_text_comes_from_locales
cargo test -p arke-app --lib ui_code_uses_theme_tokens
cargo test -p arke-app --lib every_control_is_named
cargo clippy -p arke-app --all-targets
```

Partition if a suite is slow (`nextest` slow-timeout is 10 s ×3); note any environment-only failure
baseline when reporting.

## 6. Changeset and wrap-up

```powershell
cargo xtask change minor "Quick Look key hints are clickable" --zh-TW "Quick Look 底部按鍵提示可點擊" --zh-CN "Quick Look 底部按键提示可点击"
```

Then: sync the arke-app spec section that describes the footer hints, update the task checklist,
and commit in the project's two-step order (work commit first, archive/journal commit second; no
`amend`, no `push` unless asked).