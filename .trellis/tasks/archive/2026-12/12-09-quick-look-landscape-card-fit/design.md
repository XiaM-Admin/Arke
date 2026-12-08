# Design — Quick Look 横屏视频卡片贴合比例

## 1. 改动面

| 文件 | 改动 |
| --- | --- |
| `crates/app/src/explorer_preview.rs` | `look_card_for` 推广到横屏/方形；新增 `video_fit`；`render_quick_look` 传任意已知视频比例；相关单测 |
| `crates/app/src/tests_preview_video.rs` | 新增横屏卡片 UI 测试；受影响用例按新卡片尺寸调整 |
| `.trellis/spec/arke-app/backend/media-hosts.md` | Quick Look 卡片尺寸规则 |
| `.changeset/<name>.md` | 用户可见改动（英文 / zh-TW / zh-CN） |

不动解码/宿主协议：`video_host.rs`、`vlc.rs`、共享帧尺寸（`video_frame_size` 继续按普通 stage 长边申请，卡片变小只会显示同一帧，不会放大）。

## 2. 卡片尺寸规则

`look_card_for(viewport, fit)`：

```
plain = look_card(viewport)
stage = look_stage(viewport)                 // plain 卡片的 stage
fit = Some((w,h)) 且 w>0,h>0，否则 plain

若 h > w（竖屏，保持现状）：
    picture_h = max(stage.height - video_bar_room(), 1)
    picture_w = picture_h * w / h
    width  = clamp(picture_w + 2*pdf_pad(), look_hints_min_w(), plain.width)
    height = plain.height

否则（横屏/方形，新）：
    picture = fit_rect(stage, w, h).size     // 等比放进 stage
    width  = clamp(picture.width, look_hints_min_w(), plain.width)
    height = min(picture.height + h_bar + h_ctx + 2px, plain.height)
```

- 横屏/方形不预留控制条条带：控制条仍悬浮在画面上（`ControlsState` 逻辑不变）。
- 卡片宽度被下限（640）或普通卡片宽度卡住时，画面仍是 `Contain` 居中，留背景，不裁切。
- `plain` 的 cap（`ql_max_w` / `ql_max_h`）继续生效：卡片不会超出普通卡片。

## 3. 调用点

```rust
// render_quick_look
let fit = (!fill).then(|| video_fit(&preview.body)).flatten();
let size = if fill { viewport } else { look_card_for(viewport, fit) };
```

- 新增 `video_fit(body) -> Option<(u32,u32)>`：`PreviewBody::Video` 且 `view.meta` 的 `width>0 && height>0`。
- `portrait_fit(body)` 保留，仍只用于**竖屏布局**（`video_look` 是否把控制条放进下方条带），不再作为卡片尺寸的唯一开关。
- `Ready` 前后：`meta` 未知 → plain；`Ready` 后 → 贴合卡片；无尺寸动画（沿用现有 id 不变的 `motion::appear`）。

## 4. 兼容与风险

- 竖屏数值路径不动，`a_portrait_video_gets_a_tall_card` 的断言保持。
- 横屏 16:9 在普通窗口下卡片会略微变窄/变矮（stage 比例贴合画面），原有依赖“卡片 == plain”的断言需要更新；控制条仍按 stage 放置，不依赖 fixed 卡片尺寸。
- 卡片变矮后，控制条可用 room 变小；`controls_placement` 已有 clamp，最小窗口下仍按 `s_8` 边距放置。
- `video_frame_size` 继续用 `look_area()`（普通 stage）申请帧；卡片变小只是显示同一帧的某一部分比例，不会放大，也不会裁切。
- 剧场/全屏不走 `look_card_for`，行为不变。

## 5. 测试

- 单测 `a_portrait_video_gets_a_tall_card`：保留竖屏断言；把“横屏/方形 == plain”改为按比例推导；新增 4:3（变窄）与 21:9（变矮）的断言。
- UI 测试：`Ready(1280×720)` 后卡片宽/高按 stage 比例收紧；4:3 时卡宽 < plain 宽且 stage 比例 == 4:3；`meta` 未到时仍是 plain。
- 既有视频用例全跑：`cargo test -p arke-app preview`（或按模块过滤）。

## 6. 回滚

单文件改动，回滚 `explorer_preview.rs` + 测试 + spec + changeset 即可；不涉及数据/协议迁移。
