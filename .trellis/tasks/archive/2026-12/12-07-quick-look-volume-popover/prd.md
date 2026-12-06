# PRD — Quick Look 视频音量：喇叭图标上方垂直浮层

## Goal

把 Quick Look 视频控制条里 72px 宽的横向音量滑条，改成"喇叭图标常驻 + 图标正上方垂直浮层滑条"，以节省悬浮控制条的横向空间；浮层带延迟展开/收起、拖动不收起、音量三态图标与滚轮调节。

## Background — 已确认的代码事实

- 底栏 pill 由 `video_controls()` 构建（`crates/app/src/explorer_preview.rs:4216` 起）：play、当前时间、200px seek、总时长、静音按钮（`ghost_button("ql-video-mute")`）、72px 横向音量滑条（`:4248`）、倍速 chip。
- 底栏宽高固定，手算在 `video_controls_size()`（`:5092`）：公式含 `72.` 与 6 个 `s_2` 间隙；拖动/放置依赖它（`controls_placement`），测试断言"固定尺寸 == 实际绘制尺寸"。
- 音量/静音是进程级会话偏好：`prefs.rs` 的 `VIDEO_VOLUME`（AtomicU32 f32 bits，默认 1.0）、`VIDEO_MUTED`（AtomicBool）；`set_video_volume` → `VideoCommand::SetVolume`，`toggle_video_mute`（M 键与图标共用）→ `SetMuted`。无 `lastNonZeroVolume`。
- 图标只有 `Icon::Volume`（喇叭+两道波纹）与 `Icon::VolumeMute`（喇叭+小弧+叉）；SVG 见 `assets/icons/volume.svg`、`volume-mute.svg`，枚举宏在 `assets.rs:39`。
- 滑块只有横向实现 `slider.rs:slider/slider_with_release`；canvas 画轨道/旋钮，`window.on_mouse_event` 处理按下/拖动/松开。
- 控制条已有显示状态机（`ControlsState { shown, hovered, hide_task, fade_task, ... }`，`CONTROLS_LINGER = 1.5s`）；`controls_are_busy()` 已把 `video_volume_drag` 算作"忙"。
- 横屏卡片：pill 浮在 stage 上，可在 stage 内拖动并记忆位置；卡片 `.overflow_hidden()`。竖屏卡片：pill 在画面下方的留白条里，永不上浮。
- 卡片 Stage 上有 `look_wheel_capture`（capture 阶段）：视频时普通滚轮不消费；`veil.on_scroll` 会停止列表滚动。
- GPUI（`third_party/gpui-pre`）：元素 `on_hover` 基于 hitbox 链（父元素也在链上）；`on_scroll`（bubble）在 `hitbox.should_handle_scroll` 时触发；绝对定位用 `absolute()/bottom()/left()/top()`；动画用 `motion::{appear,leave}`/`with_animation`（`FAST=120ms`、`BASE=180ms`、`EXIT=120ms`、`NUDGE=4px`），测试中默认不播放动画，定时器用 `cx.background_executor().timer` + `cx.spawn`（drop Task 即取消）。

## Requirements

### R1 底栏收窄（核心目的）

- 移除 pill 里的 72px 横向音量滑条及其一个 `s_2` 间隙。
- 喇叭图标常驻底栏（原 `ql-video-mute` 位置与点击语义保留），pill 宽度公式同步收窄。
- 底栏布局其余不变（play/时间/seek/时间/倍速 chip 不动）；竖屏留白条、拖动与位置记忆不变。

### R2 垂直浮层

- 浮层绝对定位在图标正上方，不占底栏布局；水平居中对齐图标。
- 浮层底部与图标顶部间距 6px；浮层宽 28（命中区 24–32 区间内）；视觉轨道宽 3px；滑条高度 88（整条轨道命中高度 80–120 区间内）。
- 音量方向：下 = 0%，上 = 100%；点击轨道任意位置直接跳到对应值；拖动 thumb 从 10px 放大到 12px。
- 拖动时在浮层顶部显示百分比（`65%`，字号 `fs_11`，低对比），不拖动时隐藏（布局不跳动）。
- 浮层背景：主题低对比半透明容器（`alpha(overlay, ~0.94)` + `line()` 描边 + 轻阴影 `elev_2`），圆角 `r_8`。
- 展开动画：从图标方向向上浮入 4px 并淡入（`motion::appear`，~180ms ease-out）；收起 120ms 淡出（`motion::leave`，淡出期间不响应指针）。
- 视口/卡片上方空间不足时（横屏 pill 被拖到 stage 顶部附近，卡片会裁剪溢出），浮层翻到图标下方展开；竖屏留白条始终向上。

### R3 hover 状态机

- 鼠标移入图标区域 120ms 后展开（展开计时可被移出取消）。
- 图标与浮层共享逻辑命中区：移出两者共同区域后 250ms 收起；从图标移向浮层穿过 6px 间隙不会收起。
- 拖动滑条期间（`video_volume_drag` 为真）绝不收起；松手后若指针已不在图标/浮层上，重新开始 250ms 收起计时。
- 收起动画期间指针回到图标 → 立即重新打开。
- 底栏整体淡出（`begin_hiding_controls`）或视频结束/关闭（`stop_video_session`）时重置浮层状态（任务取消、标志清零）。

### R4 图标三态与静音语义

| 状态 | 图标 |
| --- | --- |
| 正常音量（≥50%） | 喇叭 + 两道波纹（现有 `volume.svg`） |
| 正常音量（<50% 且 >0） | 喇叭 + 一道波纹（新增 `volume-low.svg`） |
| 音量拖到 0（未静音） | 无声喇叭，无斜杠（新增 `volume-off.svg`） |
| 静音 | 喇叭 + 叉（现有 `volume-mute.svg`） |

- 拖到 0：`volume=0`、保持**非静音**、记住 lastNonZeroVolume，图标立即变无声喇叭。
- 点击图标（或 M）：可听状态（未静音且音量 > 0）→ 记住当前音量、置静音、图标变斜杠；静音或音量为 0 → 恢复 lastNonZeroVolume 并取消静音。
- lastNonZeroVolume：会话级；取最近一次 ≥5% 的音量；无记录（如首次）默认 50%。
- 拖动中图标实时变化（0 立即无声）。

### R5 滚轮与键盘

- 在图标或浮层上滚轮：每滚一格 ±5%（一格 = `ScrollDelta::Lines` 的 1 行；像素滚动按 48px/格折算并累积取整）；上滚增大；变化后控制条保持显示。
- 本轮**不做** ↑/↓/Home/End 调音量（用户决定：避免与列表上下键冲突）；M 静音保持现状（与图标点击同一语义）；Tab 焦点展开不在本轮范围（应用内 Quick Look 控制条没有 Tab 焦点体系）。

### R6 约束与工程要求

- 不新增 locale 文案键（复用 `preview.video_mute` / `preview.video_unmute`；百分比为数字+`%`）；不新增 CJK 字面量（UI source guard）。
- 只用主题 token（颜色/间距/圆角/动效 token），不写魔法颜色。
- 新 SVG 通过 `assets.rs` 的 `icons!` 宏注册；`Assets` 自动内嵌。
- `media-hosts.md` 规格更新（音量浮层契约、lastNonZero、图标三态）。

### R7 测试

- 新增/更新 GPUI 测试（`tests_preview_video.rs`）：
  - 悬停图标 120ms 后浮层出现（`debug_bounds("ql-video-volume-panel")`）；移出后 250ms + 淡出结束消失（底栏尚未 1.5s 淡出的窗口内验证）。
  - 拖动浮层滑条且指针移出卡片 1.5s+ 后，浮层仍在；松手 250ms 后收起。
  - 点击图标：可听 → `SetMuted(true)`，音量记住；再点 → `SetVolume(last)` + `SetMuted(false)`，prefs 恢复。
  - 拖到 0：`prefs::video_volume() == 0`，非静音；点图标恢复 lastNonZero。
  - 滚轮在图标上：±5% 音量。
  - 底栏固定宽度公式与实际绘制宽度一致（现有断言自然覆盖）。
  - 更新 `m_toggles_the_mute_the_next_video_inherits` 的期望命令序列。
- `cargo fmt`、触及文件 `cargo clippy`、`cargo test -p arke-app -- --test-threads=1 tests::preview_video::` 全绿；收尾跑全量 app 测试。

## Acceptance Criteria

- AC1：底栏不再有横向音量滑条，宽度比现在少 72px + 一个间隙；play/seek/静音/倍速与拖动、位置记忆行为不变。
- AC2：鼠标移入喇叭图标约 120ms 后，正上方 6px 处展开 28px 宽垂直浮层；下 0% 上 100%，点击轨道跳转、拖动 thumb 放大并显示百分比；移出 250ms 后收起；拖动期间不收起。
- AC3：图标随音量实时三态（0=无声无斜杠，静音=斜杠，<50% 一道波纹）；静音/0 时点击图标恢复到 lastNonZero（默认 50%）。
- AC4：图标或浮层上滚轮每格 ±5%；M 键静音语义与图标点击一致。
- AC5：横屏 pill 拖到 stage 顶部（上方放不下浮层）时，浮层翻到图标下方且方向语义（上=增大）不变；竖屏始终向上。
- AC6：测试与静态检查全绿，规格与 changeset 更新完成；改动未提交，等待验收。

## Key Decisions

- D1（用户已选）：走 Trellis 任务；键盘音量调节本轮不做。
- D2：收起延迟 250ms（规格 200–250ms 上限，优先保证从图标到滑条的穿越不掉）；展开延迟 120ms。
- D3：lastNonZeroVolume 取"最近一次 ≥5% 的音量"，避免拖过零时记下 1% 导致恢复仍无声；无记录默认 0.5。
- D4：浮层只在打开/收起窗口内挂载；收起 ghost 用 `motion::leave`（inert，不响应指针）；隐藏即卸载，保证不可见区域不吃视频点击。
- D5：不用旋转的水平滑条；在 `slider.rs` 新增垂直实现（独立鼠标映射与绘制）。
- D6：浮层展开方向由 pill 顶边到 stage 顶边的余量决定（`panel_h + gap` 阈值），竖屏始终向上。
