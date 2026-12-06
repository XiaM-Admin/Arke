# PRD — Quick Look 视频控制条：自动淡出、可拖动、半透明

## Goal

横屏视频的播放控制条不再挡住字幕：鼠标离开卡片后它自动淡出，需要时一碰就回来；背景略透明；也可以按住空白处把它拖到画面别处，并记住位置。

## Background — 已确认的事实（代码证据）

### 控制条现状
- `video_controls(view, cx, float)`（`explorer_preview.rs` ~`:3700`）构建 pill：播放/暂停、`--:--`/时间、200px seek 滑块、总时长、静音、72px 音量滑块。横屏走 `floating(bar, false)`：`absolute().bottom(s_12).left_0().right_0()` 居中（`:4361`）；竖屏走裸 `pill(bar)` 放在 `ql-video-bar` 留白条里（不挡画面，上个任务做的）。
- `pill()`（`:4376`）：`.occlude()`、`bg(theme::overlay())` **不透明**、`shadow(elev_float)`、`h(h_ctl + s_4)`。
- 横屏字幕在画面底部 → 与 `bottom(s_12)` 的 pill 重叠。这是所有横屏视频的通病。

### 可用的机制
- **拖动**：`pdf_look`（`:3533–3590`）的 pan 拖动是现成模式：`on_mouse_down` 记 `(position, start)`，`on_mouse_move` 在 `pressed_button == Left` 时跟随，`on_mouse_up` / `on_mouse_up_out` 结束；`cursor` 在 OpenHand/ClosedHand 间切换。
- **滑块不会冲突**：`slider.rs:77` 在 `Bubble` 阶段接管自己 bounds 内的 `MouseDown` 并 `stop_propagation()`。事件子→父冒泡，所以 pill 上的 `on_mouse_down` **只在按下落在滑块/按钮之外**（pill 的空白处）才会收到——正是"按住空白处拖"的语义，无需额外判定。
- **hover**：`InteractiveElement::on_hover(|&bool, window, cx|)`（`third_party/gpui-pre/src/elements/div.rs:1737`）。
- **淡出动画**：`motion::fast()`（`FAST = 120ms`，ease-out）+ `with_animation` / `fade_in`；`.opacity(f32)` 是现成 GPUI 用法（`explorer_preview.rs:4453` 的 hover）。
- **透明**：`theme::alpha(rgba, a)`（`theme.rs:961`）。
- **状态保持**：`self.video_seek_drag`（`Rc<Cell<bool>>`）/ `video_volume_drag` 已记录"正在拖滑块"；`VideoUiState` 有 `Paused`。
- **位置记忆的先例**：`prefs.rs` 的 `set_preview_split` / `set_width` 存布局偏好到 `settings.json`（`stored_*` 取整后的 u16）；`search_history` 存本机状态到独立文件。

### 约束
- `.occlude()` 让 pill 吃掉点击（不传给画面触发播放/暂停）——拖动时也要保持。
- `motion` 可被系统设置关闭（`motion::enabled()`），关闭时直接跳到终态。
- 测试：`FakeShell` + `debug_bounds("ql-video-controls")`；`cx.simulate_mouse_down/move/up` 已在 `dragging_pans_a_zoomed_pdf` 用过。

## Requirements

### R1 自动淡出（A）
- 横屏卡片：鼠标离开卡片（`quick-look` 整个卡片，不只是 stage）**1.5 s** 后，控制条淡出到 **完全不可见**（`opacity 0`，`FAST` 120 ms）；鼠标回到卡片上立刻淡入（同样 120 ms）。
- **不淡出**的情况：播放状态为 `Paused`（用户暂停多半要看控制条）；正在拖 seek/音量滑块（`video_seek_drag` / `video_volume_drag` 为真）；正在拖控制条本身（R2）；键盘刚操作过（见 R4）。
- 淡出后 pill **不可点击**（`opacity 0` 时去掉 `occlude`，点击穿透到画面 = 播放/暂停），避免看不见的东西吃掉点击。
- 竖屏卡片（留白条里的控制条）**不淡出**：那里不挡画面。

### R2 可拖动（B）
- 按住 pill 的**空白处**（滑块、按钮之外）左键拖动，pill 跟随指针；松开停在原处。
- 拖动范围：pill 必须完整留在 stage 内（四周至少 `s_8`），到边即停。
- 拖动时光标 `ClosedHand`，悬停在空白处时 `OpenHand`。
- 位置记忆：**全局一个位置**（不按视频），存为相对 stage 的归一化坐标 `(fx, fy) ∈ [0,1]²`，表示 pill **左上角**在"可用区域"（stage 减去 pill 尺寸）中的比例——这样卡片大小/视频比例变了位置仍然合理。存到 `settings.json` 的 `video_controls_pos`（`Option<[u16; 2]>`，千分比；`None` = 默认底部居中）。
- 双击 pill 空白处 → 位置重置为默认（底部居中），清除设置。
- 拖动中控制条保持可见（R1 的例外）。

### R3 半透明背景（C）
- `pill()` 的背景从 `overlay()` 改为 `alpha(overlay(), 0.92)`——只影响视频控制条 pill，**不改** `floating()` 服务的另外三个 pill（翻页、缩放、文档缩放）：给 `pill()` 加参数，或视频控制条自己设背景。
- 竖屏留白条里的控制条同样 0.92。

### R4 键盘保持显示
- 任意视频快捷键（Space/P/K/M/←/→）触发后，控制条保持显示 **2 s** 再开始淡出计时（等同"刚动过鼠标"）。

### R5 其他不变
- 竖屏卡片的布局、续播、面板静帧、错误 notice 不变。
- 三个非视频 pill（翻页/缩放/文档缩放）外观与行为不变。

### R6 测试与交付
- GPUI 测试：
  - 鼠标离开卡片 1.5 s 后 `ql-video-controls` 的 opacity 为 0（或元素不存在）；移回后存在。
  - `Paused` 时不淡出。
  - 拖 seek 滑块期间不淡出。
  - 按住 pill 空白处拖动 → `debug_bounds("ql-video-controls")` 跟随；拖出 stage 被夹住；松开后停在原处；设置里写入 `video_controls_pos`。
  - 重开 Quick Look → pill 出现在记住的位置。
  - 双击空白处 → 回到底部居中，设置为 `None`。
  - 竖屏卡片不淡出。
- `settings.rs`：新字段 + round-trip 测试 + 旧文件兼容（`#[serde(default)]`）。
- 更新 `media-hosts.md` spec（控制条布局与淡出契约）。
- `.changeset`：`minor`。

## Acceptance Criteria

- AC1：横屏视频播放中，鼠标移出卡片 1.5 s 后控制条消失，字幕完整可见；鼠标移回，控制条 120 ms 内回来。
- AC2：暂停时控制条一直在。
- AC3：按住控制条空白处可拖到画面任意位置（完整留在 stage 内），松开后不动；关闭再打开 Quick Look 位置不变；双击空白处回到底部居中。
- AC4：控制条背景略透（0.92），字幕即使被盖也能隐约看到；其他三个 pill 不变。
- AC5：竖屏视频的控制条不淡出、不可拖（它在留白条里，没有遮挡问题）。
- AC6：`cargo test -p arke-app -- tests::preview_video settings::`、`fmt`、`clippy`（触及文件）全绿。

## Key Decisions（用户已选 A+B+C 全做）

- **D1 淡出时机**：离开卡片 1.5 s，完全消失；暂停/拖滑块/拖控制条/刚按键 2 s 内不淡出。
- **D2 拖动粒度**：全局一个位置，归一化坐标，存 `settings.json`；双击重置。不按视频记。
- **D3 透明度**：0.92，只视频控制条。
- **D4 竖屏不参与**：不淡出、不拖。

## Out of Scope

- 按视频记忆控制条位置。
- 控制条自动移到画面顶部等"智能避让字幕"。
- 字幕本身的渲染/偏移。
- 鼠标滚轮调音量、双击全屏等其他播放器功能。

## Open Questions

（无——D1–D4 已由用户"A+B+C 全做"+ 我的建议确定。）
