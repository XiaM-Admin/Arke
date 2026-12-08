# Quick Look 底部按键提示可点击

## Goal

Make the key hints in Quick Look's bottom bar clickable buttons, so a mouse user can step
through items, open, close, play/pause, seek, and turn pages without learning the keys; each click
performs exactly the action its key does.

## Background

- User request: "需求：图片或其他文件预览时，圈出的提示信息支持点击 并执行相应操作", with a
  screenshot of Quick Look's footer on an image (2026-12-08). The user chose the click model in
  Key Decisions D1 (one button per direction).
- Today `quick_look_footer` (`crates/app/src/explorer_preview.rs:5881`) draws every hint as plain
  text through a local `hint` closure (`:5896`): move (`↑`/`↓`), play (`P`/`K`, video only), seek
  (`←`/`→`, video only), pages (`←`/`→`, PDF/slides with more than one page), open (`Enter`) and
  close (`Esc`). Only the position and its two step buttons at the right (`ql-prev-item` /
  `ql-next-item`, `:5936-5969`) are clickable.
- The keyboard actions already exist and are what a click must reuse:
  - `↑` / `↓`: previous / next item (`SelectPrev` / `SelectNext`, `crates/app/src/explorer.rs:208-209`); the card follows the cursor, and `look_step` (`explorer_preview.rs:5993`) is the footer's own step helper.
  - `Enter`: open the item under the cursor (`open_selected`, `explorer.rs:4112`); Quick Look's header Open is `look_open` (`explorer_preview.rs:5975`), which closes the card and then enters a folder or opens a file.
  - `Esc`: close Quick Look after the rate menu and the theater/fullscreen unwinding (`escape`, `explorer.rs:4081`). The footer exists only in the normal card (`render_quick_look`, `explorer_preview.rs:4427-4429`), so no mode conflict is reachable from the bar.
  - `P` / `K`: play/pause the video (`explorer.rs:4565-4569`, `toggle_video_playback`).
  - `←` / `→`: seek the video by 5 s, else turn a PDF page or slide (`explorer.rs:3773-3807`, `seek_quick_look_video`, `turn_pdf_page`).
- The footer draws its hints only when the card is at least `look_hints_min_w()` wide
  (`explorer_preview.rs:5917`, `:6365`; 640 scaled px), because the bar also holds the position and
  the two step buttons. Narrower cards show only those.
- A click inside the card is already stopped from reaching the veil's click-to-close
  (`render_quick_look` card `.on_click`, `explorer_preview.rs:4420`), so buttons in the footer can
  act without dismissing Quick Look.
- UI text lives in `crates/app/locales/app.yml` (seven languages: en, zh-TW, zh-CN, de, es, pt-BR,
  ja); spacing, colors, radii and font sizes must come from `theme` (`ui_code_uses_theme_tokens`,
  `crates/app/src/tests.rs`). A user-visible change needs a `.changeset` file (English + zh-TW +
  zh-CN; `cargo xtask change minor ...`).
- Text can be measured per locale with `top_bar::text_width` (`crates/app/src/explorer_topbar.rs:647`),
  the same helper the top bar uses to size its own captions.

## Requirements

- **R1 — Every hint is a button:** Each hint currently drawn in the footer accepts a left click and
  runs its action with the same guards as the key (a list edge, a missing item, a closed menu). The
  covered actions are previous item, next item, open, close, video play/pause, video seek back,
  video seek forward, previous page and next page. Each pair the footer used to show as one group
  becomes one button per direction, each carrying its own key cap and verb (D1).
- **R2 — Same action as the key:** Clicking a hint changes exactly the state the matching key
  changes, with the same boundary rules. Previous at the first item and next at the last are
  disabled (visibly dimmed, no action, no hover). Open enters a folder or opens a file with its
  default app, then closes Quick Look; Close closes Quick Look.
- **R3 — The card survives the click:** A click on a hint never closes Quick Look, never moves
  keyboard focus away from the list, and leaves arrow keys, Enter, Esc and video keys working
  afterwards.
- **R4 — Discoverable and accessible:** A clickable hint shows the pointer cursor and a light
  hover feedback (wash background, brighter text). Each hint is a named button for assistive
  technology, including its detail ("Previous item", "Open", "Back 5 seconds"), and a disabled hint
  is announced as disabled.
- **R5 — No clipping:** Clickable hints are wider than today's text, so the footer decides by
  measurement, not by a fixed count: the four base hints (previous, next, open, close) are drawn
  whenever the card is at least `look_hints_min_w()`; content-specific hints (play, seek back,
  seek forward, previous page, next page) are added in that order only while they fit beside the
  position and its step buttons. Nothing is ever clipped, and the right-side cluster keeps its room
  at every width.
- **R6 — Everything else unchanged:** Keyboard bindings, the header's Open/Open with/Close,
  the right-side step buttons, theater/fullscreen (which have no footer), the side preview pane and
  the wheel/zoom behavior stay as they are. The footer's height, font sizes and existing labels
  keep their look; only the hints' interaction is added.

## Acceptance Criteria

- **AC1:** On an image preview in a wide card, the footer shows clickable "↑ 上一个", "↓ 下一个",
  "Enter 打开" and "Esc 关闭". Clicking next moves the list cursor down and the preview follows;
  clicking previous moves it back; clicking open opens the item and closes Quick Look; clicking close
  closes Quick Look.
- **AC2:** At the first item the previous hint is disabled: a click leaves cursor and preview
  unchanged. At the last item the next hint is disabled likewise. The same rule holds after
  stepping with clicks.
- **AC3:** A video preview additionally shows clickable play/pause, seek back and seek forward
  hints; clicking them toggles playback and jumps ±5 s. A PDF or slide deck with several pages
  shows clickable previous/next page hints that turn the page.
- **AC4:** Clicking any hint leaves Quick Look open (except Open/Close, which are meant to leave it)
  and the list keeps keyboard focus: `↓` after a click still moves the cursor.
- **AC5:** At the narrowest card that shows hints (the portrait-video minimum), the four base hints
  are drawn and their bounds stop left of the position cluster; no content-specific hint is ever
  drawn clipped, and below the threshold no hint is drawn, as today.
- **AC6:** Every new UI string exists in all seven locale blocks; the targeted GPUI tests,
  `cargo fmt --check` and `cargo clippy -p arke-app` pass.

## Key Decisions

- **D1 (user, 2026-12-08): one button per direction.** `↑ 上一个` `↓ 下一个`, `← 快退` `→ 快进`,
  `← 上一页` `→ 下一页` — every visible hint, key cap and words alike, is the hit target. The
  alternative (keeping the grouped look and making only the key caps clickable) was rejected
  because clicking the words would do nothing and the affordance would be easy to miss.
- **D2: fit by measurement, not by a fixed hint count.** Label lengths differ a lot between the
  seven languages, and splitting pairs made the row wider; measuring with `top_bar::text_width` and
  dropping the extra hints only when they do not fit keeps every language free of clipping without
  a per-language table.

## Out of Scope

- Making the right-side step buttons or the header buttons behave differently.
- New keyboard shortcuts, configurable hints, or remembering hint clicks.
- The side preview pane's info/action rows.
- Footer layout in theater/fullscreen (it has no footer there by design).
- A general clickable-shortcut component for the rest of the app.