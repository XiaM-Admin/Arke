# Design — Quick Look 视频控制条：自动淡出、可拖动、半透明

## 1. 边界与改动面

| 文件 | 改动 |
| --- | --- |
| `crates/app/src/explorer_preview.rs` | 淡出状态机（hover + 定时器）、拖动、pill 透明度、竖屏分支不变；新字段 `video_controls: ControlsState` |
| `crates/app/src/explorer.rs` | `Explorer` 加 `video_controls` 字段（初始化） |
| `crates/app/src/settings.rs` | `Settings.video_controls_pos: Option<[u16; 2]>` + round-trip 测试 |
| `crates/app/src/tests_preview_video.rs` | 7 个 GPUI 测试 |
| `.trellis/spec/arke-app/backend/media-hosts.md` | 控制条布局/淡出/拖动契约 |
| `.changeset/` | `minor` |

不改动：`slider.rs`、`theme.rs`、`motion.rs`、`prefs.rs`（位置存 settings，不走 prefs 的原子变量——它要进导出/备份吗？**不进**：位置是本机布局偏好，但 `settings.json` 里已有 `preview_width`/`column_view_widths` 这类布局字段，与之同列即可，导出带着也无害）、`video_host.rs`、竖屏路径。

## 2. 状态（`Explorer`）

```rust
/// Quick Look's video controls: whether they're shown, and where they were dragged to.
#[derive(Default)]
pub(crate) struct ControlsState {
    /// Shown (1) or hidden (0) as drawn; `fade` animates between them.
    shown: bool,
    /// The fade in progress.
    fade: Option<Task<()>>,            // 用 with_animation 的 t，不需要 Task；见 §2.1
    /// When the pointer last left the card / a key was pressed: the hide countdown restarts from it.
    idle_since: Option<Instant>,
    /// The hide countdown.
    hide_task: Option<Task<()>>,
    /// A drag of the bar in progress: where the pointer pressed, and the bar's top-left then.
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
}
```

**简化**：`shown` 用 `bool`，淡入淡出用 `motion::fast()` 的 `with_animation(id, fast(), |el, t| fade_in(el, t))`（显示）和 `exit()`（隐藏）——但 `with_animation` 在 t 到 1 后保持终态，不会"消失"。做法：**两个渲染分支**——`shown == true` → 正常 pill 包在 `with_animation(FAST, fade_in)`；`shown == false` → `inert` + `opacity(0)` 的同一 pill（保留布局位置，点击穿透），或干脆不渲染。

选**不渲染**（`shown == false` 时 `video_controls` 返回 `None`，`video_look` 不 `.child()`）：GPUI 淡出用 `motion::leave` 的 `Leaving` 机制又太重（它是给整个面板的）。折中：隐藏时**不渲染** pill，淡出动画用 `motion::fast()` 的 `with_animation` 包 pill，`opacity = t`，在 t→0 过程中渲染——这需要一个显式的"过渡"状态。

**最终状态机**（三态，避免动画与逻辑纠缠）：
```rust
enum Shown { Visible, Hiding, Hidden }   // Hiding: 120 ms 动画进行中
shown: Shown,
hide_task: Option<Task<()>>,             // 1.5 s 后 Visible → Hiding
```
- `Visible`：pill 正常渲染。
- `Hiding`：pill 以 `with_animation("ql-video-controls-fade", motion::fast(), |el, t| el.opacity(1. - t))` 渲染；动画结束（`motion` 用 `with_animation` 的 completion 回调？GPUI 的 `with_animation` 没有 completion；用 `cx.spawn(timer(FAST))` 在进入 `Hiding` 时启动，到点置 `Hidden`）。
- `Hidden`：不渲染。
- `Hidden → Visible`：直接置 `Visible` + `with_animation(.., fade_in)` 120 ms（动画只是视觉，状态立刻 Visible，点击立刻可用）。

`motion::enabled() == false` 时跳过 `Hiding`，直接 `Hidden`。

### 2.1 淡出计时
- `on_hover` 挂在**卡片** `quick-look` div（`render_quick_look`）：`hovered == false` → `start_hide_countdown(cx)`；`hovered == true` → 取消倒计时，`show_now(cx)`。
- `start_hide_countdown`：若 `Paused` / 拖滑块 / 拖控制条 → 不启动。否则 `hide_task = spawn(timer(1.5 s) → 若仍满足条件 → begin_hiding)`。
- `show_now`：`hide_task = None`；`shown = Visible`；`cx.notify()`。
- 键盘：`toggle_video_playback` / `seek_video_to` / `toggle_video_mute` 末尾调 `touch_controls(cx)` = `show_now` + 若鼠标不在卡片上则重启 1.5 s 倒计时（R4 说 2 s；统一用一个常量 `CONTROLS_LINGER = 1.5 s`——键盘 2 s 和鼠标 1.5 s 的差别用户感知不到，一个常量更好维护）。**决定：统一 1.5 s**，PRD R4 的"2 s"改为 1.5 s。
- 滑块拖动结束（`flush_video_seek`）：`touch_controls(cx)`。
- 需要知道"鼠标在不在卡片上"：`ControlsState.hovered: bool`，由 `on_hover` 维护。

### 2.2 拖动（B）
pill 的 `on_mouse_down(Left)`（只在空白处触发，滑块/按钮已 `stop_propagation`）：
```
drag = Some((e.position, bar_top_left))   // bar_top_left 从 debug_bounds 取不到；用渲染时记录的 offset
```
pill 用 `.absolute().left(x).top(y)` 放置（替代 `floating()` 的 `bottom/left_0/right_0` 居中）：`x, y` 由 `placement(stage_size, bar_size, pos)` 算出。拖动时 `bar_top_left = start_bar + (e.position - start_pointer)`，clamp 到 `[s_8, stage - bar - s_8]`，反算归一化 `(fx, fy)` 写回 `self.video_controls.dragged: Option<(f32, f32)>`，`cx.notify()`。松开（`on_mouse_up` / `on_mouse_up_out`）→ `drag = None`，把 `(fx, fy)` 存到 settings（千分比 u16）。
- pill 尺寸：渲染时由内容决定（~470×48）。`placement` 需要 bar 尺寸：用上一帧的 `debug_bounds`？不可靠。**用固定宽度**：pill 内容固定（播放键 32 + 38 + 200 + 38 + 静音 32 + 72 + gaps ≈ 470）。量一次：把各 `flex_none` 宽度相加得 `video_controls_w()` 常量函数，高度 `h_ctl + s_4`。这样 `placement` 不依赖测量。
- `on_hover(true)` 时 pill `cursor` = `drag.is_some() ? ClosedHand : OpenHand`。
- 双击：`on_click` 带点击次数？GPUI 的 `ClickEvent` 有 `down.click_count`。用 `on_mouse_down` 检查 `e.click_count == 2` → 重置 `dragged = None` + 清设置。

### 2.3 位置存储
```rust
// settings.rs
/// Where Quick Look's video controls were dragged to: the bar's top-left as a share of the room
/// it can move in (stage minus the bar), in tenths of a percent. `None`: bottom center.
#[serde(default)]
pub(crate) video_controls_pos: Option<[u16; 2]>,
```
存：`SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| st.video_controls_pos = Some([fx, fy]), cx))`，与 `save_preview_width` 同模式（自动 schedule_save）。
读：渲染时 `SettingsStore::try_global(cx).and_then(|s| s.read(cx).settings.video_controls_pos)` → `(fx, fy)`；`None` → 底部居中 `(0.5, 1.0)`。

### 2.4 竖屏分支
`portrait == true` 时：不走 `Shown` 状态机（始终渲染），不走拖动，pill 同样 `alpha(overlay(), 0.92)`。

## 3. 布局：`video_look` 横屏分支

```rust
// 横屏：stage 相对定位，pill 绝对定位在算出的 (x, y)
let stage = div().id("ql-video").relative().size_full().child(picture);
match self.video_controls.shown {
    Shown::Hidden if !portrait => stage,                                  // 不渲染
    _ => stage.child(self.video_controls_at(view, cx))                    // 含 fade / 拖动 / 放置
}
```
`video_controls_at`：`div().absolute().left(x).top(y).w(controls_w()).child(pill_with_drag)`；`Shown::Hiding` 时外层包 `with_animation(FAST, |el, t| el.opacity(1. - t))`。`pill` 内 `.occlude()` 保留（可见时吃点击）。

## 4. 透明度（C）
`pill()` 加 `bg` 参数不优雅；视频控制条不走 `pill()`，自己写 `video_pill(bar)`：复制 `pill()` 的样式但 `.bg(theme::alpha(theme::overlay(), 0.92))`。**或** `pill()` 加 `fn pill_with_bg(pill, bg)`，`pill()` = `pill_with_bg(pill, overlay())`。选后者（一处样式，两个入口）。

## 5. 数据流

```
hover(card) false ─► start_hide_countdown ─► 1.5s ─► (not paused/dragging) ─► Shown::Hiding ─120ms─► Hidden
hover(card) true  ─► show_now (Visible, cancel task)
key/slider release ─► touch_controls ─► show_now + (not hovered ? restart 1.5 s)
pill empty area mouse_down ─► drag = Some(..) ─► mouse_move ─► offset + clamp ─► notify
mouse_up ─► drag = None ─► save (fx, fy) to settings
double click ─► dragged = None, settings None
render ─► placement(stage, controls_w(), pos) ─► absolute left/top
```

## 6. 兼容性与风险

> **实施偏差（已修）**：设计 §2.2 把 move/up 处理器挂在 pill 上。实现后测试发现 GPUI 的 `on_mouse_move` 只在指针**悬停在该元素上**时触发（`div.rs:308` `hitbox.is_hovered`），而 pill 很小、指针一拖就离开，所以 pill 上的 move 根本不触发。修法：pill 只留 `on_mouse_down`（起点）和光标，**move / up / up_out 挂到 stage**（`controls_drag_on_stage`），和 `pdf_look` 的 pan 一样——stage 是拖动能到的整个范围，只在 `drag.is_some()` 时干活。
>
> 另两处测试层的发现：(1) `slider.rs:100` 会在任何 `pressed_button != Left` 的 move 上清除拖动态，所以“拖 seek 期间不淡出”的测试必须**真实按住 seek 滑块**，不能只 `set(true)`；(2) `simulate_click` 硬编码 `click_count: 1`，双击要用 `simulate_event(MouseDownEvent { click_count: 2, .. })`；拖到 stage 边缘 1px 处 hit-test 可能落空，测试目标点取边缘内 6px。

- **`on_hover` 的可靠性**：GPUI 的 `on_hover` 在元素被 `occlude` 的子元素覆盖时仍对父元素触发（hit test 到子元素也算父元素内）。卡片是整个 Quick Look 的容器，hover 判定覆盖标题栏/底栏——鼠标在底栏也算"在卡片上"，合理。
- **淡出期间点击**：`Hiding` 中 pill 仍 `occlude`，点击被吃但按钮仍可点（120 ms 内）。可接受。
- **`Hidden` 后键盘**：Space 是播放/暂停——但 Space 在 Quick Look 里是什么？查：`toggle_video_playback` 由 `p`/`k` 和点击画面触发；Space 在 Quick Look 打开时关闭 Quick Look（`toggle_quick_look`）。所以 `Hidden` 时 Space 关闭 Quick Look，符合预期；点击画面 → `toggle_video_playback` → `touch_controls` → 显示。
- **测试里的 `simulate_*` 与 `on_hover`**：`VisualTestContext::simulate_mouse_move` 会触发 hit test → `on_hover`。`run_until_parked` 推进定时器（`cx.background_executor().timer` 在测试里由 `advance_clock` 控制——需查 `tests_motion.rs` 怎么处理动画/定时器）。**实施时先确认**：若 `timer` 在测试中不自动推进，用 `cx.executor().advance_clock(1.5s)`。
- **回归面**：`floating()` 的三个其他调用者不变；竖屏不变；`pill()` 行为不变（新入口只是参数化）。
- **回滚**：单 commit。

## 7. 测试矩阵

| 测试 | 断言 |
| --- | --- |
| `the_controls_fade_when_the_pointer_leaves` | Ready+State(playing) → 鼠标移出卡片 → `advance_clock(1.5s+120ms)` → `debug_bounds("ql-video-controls").is_none()`；移回 → `is_some()` |
| `paused_video_keeps_its_controls` | State(paused) → 移出 → 推进 2 s → 仍 `is_some()` |
| `dragging_the_seek_bar_keeps_the_controls` | 移出 + `video_seek_drag.set(true)` → 推进 → 仍 `is_some()` |
| `the_controls_can_be_dragged_out_of_the_way` | 记 bounds → `mouse_down(pill 空白处)` → `mouse_move(+200, -150)` → `mouse_up` → bounds 移动了约 (+200, -150)；settings `video_controls_pos == Some(..)` |
| `a_dragged_bar_stays_inside_the_stage` | `mouse_move` 到 stage 外 → bounds 仍在 stage 内（四边 ≥ s_8） |
| `a_dragged_bar_stays_where_it_was_put` | 拖动 → Esc → Space → Ready → bounds == 拖动后的位置 |
| `a_double_click_puts_the_bar_back` | 拖动 → 双击空白处 → bounds == 默认位置；settings `None` |
| `a_portrait_video_keeps_its_controls` | 竖屏 Ready → 移出 → 推进 → `ql-video-bar` 仍在 |
| `settings::tests::video_controls_pos_round_trips` | `Some([500, 1000])` → 文件 → 读回；缺字段 → `None` |

## 8. 规范更新（Phase 3.3）
`media-hosts.md` 新增 "Video controls overlay" 小节：三态 `Shown`、`CONTROLS_LINGER`、`video_controls_pos` 归一化语义、拖动只认空白处（滑块/按钮冒泡已 stop）、竖屏不参与、pill 0.92 只视频。
