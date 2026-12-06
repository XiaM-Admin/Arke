# Implement — Quick Look 视频控制条：自动淡出、可拖动、半透明

顺序：设置字段（独立）→ 透明度（最小）→ 淡出状态机 → 拖动 → 测试 → 交付。

## 0. 前置

- [ ] `task.py start` 已执行。
- [ ] 读 `media-hosts.md`（控制条现状与 `pill()`/`floating()` 约定）、`settings-json.md`（加字段规范）。
- [ ] 基线：`cargo test -p arke-app -- --test-threads=1 tests::preview_video:: settings::` 全绿。

## 1. 设置字段 `settings.rs`

- [ ] `Settings` 加 `#[serde(default)] pub(crate) video_controls_pos: Option<[u16; 2]>`，`Default` 处 `None`。doc：归一化坐标（千分比，pill 左上角在可用区域的比例），`None` = 底部居中。
- [ ] 测试 `video_controls_pos_round_trips`（在现有 round-trip 测试旁）：`Some([500, 1000])` 序列化→`parse_settings` 读回；`{}` → `None`。
- [ ] 验证：`cargo test -p arke-app -- settings::`

## 2. pill 透明度（C）

- [ ] `pill()` → 委托 `pill_on(pill, bg: Rgba)`；`pill()` = `pill_on(pill, theme::overlay())`（三个非视频调用者不变）。
- [ ] `video_controls` 的 pill 用 `pill_on(bar, theme::alpha(theme::overlay(), 0.92))`，竖屏分支同样。
- [ ] 验证：`cargo test -p arke-app -- --test-threads=1 tests::preview_video::`（无回归）。

## 3. 淡出状态机（A）

- [ ] `ControlsState { shown: Shown, hovered: bool, hide_task: Option<Task<()>>, hide_anim: Option<Task<()>>, drag: Option<(Point<Pixels>, Point<Pixels>)>, dragged: Option<(f32, f32)> }`，`enum Shown { Visible, Hiding, Hidden }`，`Default` = `Visible`。
- [ ] `Explorer` 加字段 `video_controls: ControlsState`（`explorer.rs` 初始化处）。
- [ ] 常量 `CONTROLS_LINGER: Duration = 1.5s`。
- [ ] 卡片 `quick-look` div 加 `.on_hover(cx.listener(|this, hovered, _, cx| this.controls_hovered(*hovered, cx)))`：
  - `hovered == false` → `this.start_hide_countdown(cx)`
  - `hovered == true` → `this.show_controls_now(cx)`
- [ ] `start_hide_countdown`：`hovered = false`；若 `Paused` / `video_seek_drag.get()` / `video_volume_drag.get()` / `drag.is_some()` → return；`hide_task = Some(cx.spawn(timer(LINGER) → this.update(|t, cx| t.begin_hiding(cx))))`。
- [ ] `begin_hiding`：若 `hovered` 已 true 或条件不再满足 → return；`motion::enabled()` 否 → `shown = Hidden`，notify；是 → `shown = Hiding`，notify，`hide_anim = spawn(timer(FAST) → Hidden, notify)`。
- [ ] `show_controls_now`：`hovered = true`；`hide_task = None`；`shown = Visible`；notify。
- [ ] `touch_controls(cx)`（键盘/滑块释放后）：`show_controls_now` 的显示部分，但 `hovered` 不改；若 `!hovered` → `start_hide_countdown`。
- [ ] 调用点：`toggle_video_playback`、`seek_video_to`、`toggle_video_mute`、`flush_video_seek` 末尾 `self.touch_controls(cx)`。
- [ ] `video_look` 横屏分支：`Hidden` → 不渲染控制条；`Hiding` → `with_animation("ql-video-controls-fade", motion::fast(), |el, t| el.opacity(1. - t))`；`Visible` → 正常。**先仍用 `floating()` 放置**（拖动在步骤 4 换成绝对定位）。
- [ ] 验证：`cargo test -p arke-app -- --test-threads=1 tests::preview_video::`（现有测试在鼠标从未移动时 `hovered == false`——**默认 `Visible` 且没有 hover 事件就不会启动倒计时**，所以不回归；确认）。

## 4. 拖动（B）

- [ ] 常量函数 `video_controls_w() -> Pixels`：各 `flex_none` 之和（ghost_button 宽 ×2 + 38 + 200 + 38 + 72 + gaps + p）。从 `video_controls` 的 builder 里把数字抽出来对齐。
- [ ] `placement(stage: Size<Pixels>, bar: Size<Pixels>, pos: (f32, f32)) -> Point<Pixels>`：`x = s_8 + (stage.w - bar.w - 2*s_8) * fx`，`y` 同理。
- [ ] 读位置：`self.video_controls.dragged.or(settings.video_controls_pos.map(千分比→f32)).unwrap_or((0.5, 1.0))`。
- [ ] 横屏分支替换 `floating()`：`div().absolute().left(x).top(y).w(video_controls_w()).child(pill_with_handlers)`；`pill_with_handlers` 加：
  - `.on_mouse_down(Left, |this, e, _, cx| { if e.click_count == 2 { reset } else { drag = Some((e.position, bar_origin)) } cx.stop_propagation() })`——`bar_origin` = `(x, y)` 渲染时算好的，存进 `ControlsState.placed: Point<Pixels>`。
  - `.on_mouse_move(|this, e, _, cx| { if let Some((start, origin)) = drag && e.pressed_button == Some(Left) { let new = origin + (e.position - start); clamp to [s_8, stage - bar - s_8]; dragged = Some(normalize(new)); notify } })`
  - `.on_mouse_up(Left, ..)` / `.on_mouse_up_out(Left, ..)` → `drag = None`，保存到 settings。
  - `.cursor(if drag.is_some() { ClosedHand } else { OpenHand })`。
- [ ] `stage` 尺寸：渲染时 `self.look_area()`（已有）。
- [ ] 保存：`save_video_controls_pos(cx)`：`SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| st.video_controls_pos = dragged.map(to_permille), cx))`，同 `save_preview_width` 模式。
- [ ] 双击重置：`dragged = None` + `video_controls_pos = None`。
- [ ] 验证：`cargo test -p arke-app -- --test-threads=1 tests::preview_video::`。

## 5. GPUI 测试 `tests_preview_video.rs`

- [ ] 淡出：`Ready`+`State(playing)` → `cx.simulate_mouse_move(卡片外, None)` → `cx.executor().advance_clock(LINGER + FAST + 50ms)` → `run_until_parked` → `debug_bounds("ql-video-controls").is_none()`；移回卡片内 → `is_some()`。
- [ ] 暂停不淡出；拖 seek 不淡出（`video_seek_drag.set(true)` 后移出）。
- [ ] 拖动：`mouse_down(pill 空白处 = pill 右端往左 6px？—— 空白在 `time` 标签与滑块之间，取 `pill.left + 70`，即播放键 32 + gap + 时间标签 38 之后、滑块之前)` → `mouse_move(+200, -150)` → `mouse_up` → `debug_bounds` 移动 ≈ (+200, -150)。
- [ ] 夹住：`mouse_move` 到 stage 外 → bounds 仍在 stage 内。
- [ ] 记忆：拖动 → `escape` → `space` → `Ready` → bounds == 拖后位置。
- [ ] 双击：`simulate_click` ×2（或 `mouse_down` 两次同点）→ 回默认；`SettingsStore::global(cx).read(cx).settings.video_controls_pos == None`。
- [ ] 竖屏不淡出：竖屏 `Ready` → 移出 → 推进 → `ql-video-bar` 仍在。
- [ ] 验证：`cargo test -p arke-app -- --test-threads=1 tests::preview_video::`

## 6. 全量验证

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --locked -p arke-app --all-targets -- -D warnings 2>&1 | grep -v tests_tabs`（基线预存在）
- [ ] `cargo test -p arke-app -- --test-threads=1 tests::preview_video:: video_host:: explorer::preview::zoom_tests tests::quick_look:: video_positions:: settings::`
- [ ] 手动：横屏带字幕视频 → 鼠标移开 1.5 s 控制条消失、移回出现；暂停时一直在；拖控制条空白处到画面上方 → 关闭再开仍在那里；双击空白处回底部。

## 7. 交付物（Phase 3）

- [ ] `.changeset` minor（`cargo xtask change minor ...`）。
- [ ] `media-hosts.md` "Video controls overlay" 小节（design §8）。
- [ ] Conventional Commit：`feat(preview): Quick Look's video controls fade when idle, can be dragged aside, and let the picture through`。
- [ ] `task.py archive --skip-branch-validation` → `chore(task): archive …`；journal。

## 风险文件与回滚点

| 文件 | 风险 | 回滚 |
| --- | --- | --- |
| `settings.rs` 新字段 | 无（`#[serde(default)]`） | 步骤 1 独立可提交 |
| `pill()` 参数化 | 三个非视频 pill 外观变化 | `pill()` 入口行为逐字节等价；现有 `quick_look` 测试守住 |
| 淡出状态机 | 现有测试里鼠标从未移动 → `hovered=false` 但无事件 → 不启动倒计时（设计如此） | 若回归，默认 `hovered = true` |
| 拖动 vs 滑块 | 事件冒泡：滑块先 `stop_propagation`，pill 只收空白处 | 已从 `slider.rs:77` 确认 |
| `video_controls_w()` 与实际渲染不符 | pill 内容变化后拖动 clamp 用错宽度 | 用 `debug_bounds` 在测试里断言实际宽度 == 常量 |

## 审查门

- 步骤 3 后：现有 22 个 `preview_video` 测试不变通过（鼠标从未移动 → 不淡出）。
- 步骤 4 后：拖动测试的 `debug_bounds` 宽度 == `video_controls_w()`。
- 步骤 6 全绿后进 Phase 3。
