# PRD — Quick Look 横屏视频卡片贴合比例

## Goal

空格打开 Quick Look 预览视频时，卡片的外框跟随视频画面比例收紧：横屏和方形视频也不再固定用普通横版卡片，而是让卡片正好包住完整画面（不裁切）。竖屏视频现有的“窄卡片 + 画面下控制条”保持不变；剧场/全屏模式保持不变。

## Background — 已确认的事实

- `look_card_for(viewport, fit)`（`crates/app/src/explorer_preview.rs:6723`）目前只对竖屏（`h > w`）收紧宽度：高度仍是普通卡片高度，宽度 = 画面宽 + 两侧 `pdf_pad()`，下限 `look_hints_min_w()`（640），上限普通卡片宽度。
- 横屏、方形、`None`（尺寸未知）一律返回普通卡片 `plain`；普通卡片的 stage 比例通常不等于视频比例，`video_look` 用 `ObjectFit::Contain` 居中，四周留下卡片背景（`look_backdrop`）。
- 画面本身从不裁切：解码按原比例（`video_host::fit_size` / VLC `output_layout`），绘制 `Contain`。
- 竖屏布局（控制条在画面下方的条带里）由 `portrait_fit(body)`（`h > w`）决定；横屏/方形仍是控制条悬浮在画面上。
- 剧场/全屏由 `look_mode.immersive()` 决定，卡片 = 整个 viewport，不走 `look_card_for`。
- 卡片高度/宽度的 chrome 常量：`theme::h_bar()`（标题栏）、`theme::h_ctx()`（底栏）、2px 上下边线；`look_stage()` 已按这些扣除。
- 既有测试：`quick_look_card_follows_the_window` 与 `a_portrait_video_gets_a_tall_card`（`explorer_preview.rs` 内联测试）以及 `tests_preview_video.rs` 的竖屏/剧场用例；`look_card_for` 目前断言横屏/方形返回 `plain`。

## Requirements

### R1 横屏/方形视频的卡片贴合画面

- 视频 `meta` 已知且 `width > 0 && height > 0`、模式为 Normal 时：
  - 把画面按原始比例放进**普通卡片的 stage**（`look_stage(viewport)`），得到 `picture_w × picture_h`。
  - 横屏/方形（`height <= width`）：卡片宽 = `picture_w`（下限 `look_hints_min_w()`，上限普通卡片宽），卡片高 = `picture_h + h_bar + h_ctx + 2px`（上限普通卡片高）。
  - 竖屏（`height > width`）：保持现有算法——卡片高 = 普通卡片高；可用画面高 = stage 高 − `video_bar_room()`；卡片宽 = 画面宽 + `2 × pdf_pad()`，同样受下限/上限约束。
- `meta` 未到（Loading / 无尺寸）或非视频：返回普通卡片，行为不变。
- 卡片在窗口中居中；尺寸变化不做动画（与现有 `Ready` 后切换一致）。

### R2 不裁画面

- 画面仍按原比例解码、`ObjectFit::Contain` 绘制；卡片收紧只去掉卡片背景，不改变画面内容。
- 当卡片宽度被 `look_hints_min_w()` 或普通卡片宽度卡住而大于画面宽时，画面居中、两侧留背景（仍不裁切）。

### R3 其它模式与布局不变

- 剧场/全屏仍是整个 viewport，不套用贴合尺寸。
- 横屏/方形的控制条仍悬浮在画面上（`ControlsState` 的拖动/淡出逻辑不变）；竖屏仍是画面下方的控制条条带。
- 底栏按键提示的宽度下限、标题栏、阴影、圆角、动画、PDF/图片/文本等其它内容的卡片尺寸都不变。

### R4 测试与文档

- 更新 `look_card_for` 的单测：横屏、方形不再等于 `plain`，给出按比例推导的期望值；竖屏用例保持。
- 新增一个 UI 测试：横屏视频 `Ready` 后卡片按画面比例收紧（如 4:3 卡宽 < 普通卡宽、stage 比例等于画面比例）。
- 同步 `.trellis/spec/arke-app/backend/media-hosts.md` 中 Quick Look 卡片/布局约定（如有）。

## Acceptance Criteria

- [ ] 16:9 视频在普通窗口里，卡片宽/高收紧到画面比例（stage 不再有上下/左右背景条），画面完整。
- [ ] 4:3 视频得到更窄的卡片（高度仍为普通卡片高），画面完整、无裁切。
- [ ] 21:9 视频得到更矮的卡片（宽度为普通卡片宽），画面完整、无裁切。
- [ ] 方形视频得到按画面宽度收紧的卡片，画面完整。
- [ ] 竖屏 9:16 / 3:4 的现有卡片尺寸、控制条条带行为不变（既有测试全过）。
- [ ] `meta` 未知、非视频、剧场/全屏：卡片与现状一致。
- [ ] 卡片宽度不低于 `look_hints_min_w()`、不超过普通卡片宽；底栏按键提示不被裁。
- [ ] `cargo test -p arke-app preview` / `quick_look` 相关用例通过；`cargo fmt --check`、`cargo clippy` 改动文件无新增警告。
- [ ] 用户可见改动有 `.changeset/*.md`（英文 + zh-TW + zh-CN）。
