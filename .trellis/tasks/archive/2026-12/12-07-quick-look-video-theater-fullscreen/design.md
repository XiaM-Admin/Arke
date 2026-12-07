# Design — Quick Look 视频剧场/全屏

## 1. 状态

`explorer_preview.rs`：

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LookMode {
    #[default]
    Normal,
    Theater,
    Fullscreen { from_theater: bool },
}

impl LookMode {
    pub(crate) fn immersive(self) -> bool { !matches!(self, LookMode::Normal) }
}
```

`Explorer`（`explorer.rs`）新增：

- `pub(crate) look_mode: LookMode`（Default Normal）
- `pub(crate) look_exit_pending: bool`（淡出结束后待退出系统全屏）
- `video_click: Option<Task<()>>`（画面单击延迟判别）

## 2. 模式操作（`impl Explorer`，explorer_preview.rs）

- `toggle_look_theater(window, cx)`：需 `quick_look`。Normal→Theater；Theater→Normal；Fullscreen→`window.toggle_fullscreen()` + Theater。`cx.notify()`。
- `toggle_look_fullscreen(window, cx)`：需 `quick_look`。Fullscreen{from} → `toggle_fullscreen()` +（from ? Theater : Normal）；否则 `toggle_fullscreen()` + Fullscreen{from_theater: mode==Theater}。
- `unwind_look_mode(window, cx) -> bool`：Fullscreen→退出并回来源；Theater→Normal；Normal→false。Esc 用。
- `stop_video_session`：额外 `self.video_click = None`。
- `after_quick_look`：若 `look_mode.immersive()`：记录 `was_fullscreen`，`look_mode = Normal`；若 was_fullscreen → `look_exit_pending = true`；`cx.notify()`。
- `before_render`（`explorer_view.rs`）：`if std::mem::take(&mut self.look_exit_pending) { window.on_next_frame(|window, _| window.toggle_fullscreen()); }`（渲染期不用平台调用直接改窗口，沿用 `slot_probe` 的 on_next_frame 模式）。

## 3. 渲染

`render_quick_look`：

- `let fill = self.look_mode.immersive();`
- `let size = if fill { viewport } else { look_card_for(viewport, portrait_fit(&preview.body)) };`
- 卡片：`fill` 时 `.rounded(px(0.))`、无 `elev_3`、无外边距（尺寸即 viewport）；`.when(!fill, |d| d.rounded(theme::r_12()).shadow(theme::elev_3()))`。
- 底栏：`.when(!fill, |d| d.child(self.quick_look_footer(preview, size.width, cx)))`；顶栏保留。
- 关闭 ghost 复用同一渲染，`look_mode` 在 ghost 结束后才复位，幽灵保持铺满淡出。
- `look_area()`：`fill` 时 `look_stage_fill(viewport) = size(viewport.w, viewport.h − h_bar − px(1.))`；否则原 `look_stage`。对应 `quick_look_middle` 的 1px 上边框（无底栏时只 1 条 hairline）。
- 竖屏分支（`video_look` 的 strip）不变，只是 stage 更大。

尺寸公式：`video_controls_size()` 末尾再加 `+ theme::h_ctl() * 2. + theme::s_2() * 2.`（两个按钮 + 两个间隙）；builder 中速度 chip 之后追加两个 `ghost_button`。

## 4. 按钮与图标

- `ql-video-theater` / `ql-video-fullscreen`（`ghost_button`，带 tooltip）。
- 图标随 `look_mode`：
  - theater：非剧场 `Icon::Theater`，剧场/全屏 `Icon::TheaterExit`；
  - fullscreen：非全屏 `Icon::Fullscreen`，全屏 `Icon::FullscreenExit`。
- 新 SVG（16×16，1.3 stroke，圆角线条）：
  - `theater.svg`：屏幕左右向外扩展箭头；`theater-exit.svg`：向内收。
  - `fullscreen.svg`：四角外扩括角；`fullscreen-exit.svg`：四角内收。
- 文案 4 键 × 7 语言（en「Theater mode」「Leave theater」「Full screen」「Leave full screen」等）。

## 5. 键盘 / 双击

- `on_list_key_down` 视频分支（现有 P/K/M 处）追加：
  - `t` → `toggle_look_theater(window, cx)`，`stop_propagation`；
  - `f` → `toggle_look_fullscreen(window, cx)`，`stop_propagation`。
- F11：`actions!` 加 `ToggleLookFullscreen`；`bind_keys` 加 `KeyBinding::new("f11", ToggleLookFullscreen, list)`；handler 调 `toggle_look_fullscreen`（无 Quick Look 视频时直接返回，不消费）。
- 双击：
  - `PICTURE_CLICK_DELAY = 300ms`。
  - `video_look` 的 `.on_click` 改走 `video_picture_clicked(e, window, cx)`：
    - `double = ClickEvent::Mouse(m) && m.down.click_count >= 2`。
    - double：`let already = self.video_click.take().is_none()`；若 `already` 先 `toggle_video_playback`（补偿慢速双击的第一击）；再 `toggle_look_theater`。
    - single：`self.video_click = Some(cx.spawn(timer(300ms) → update: video_click=None; toggle_video_playback))`。
  - 键盘触发的 ClickEvent 视作单击（延迟后执行）。
- Esc（`escape()`）：倍速菜单之后、Quick Look 关闭之前插入 `if self.unwind_look_mode(window, cx) { return; }`（`escape` 拿得到 `window`）。

## 6. 全屏生命周期

- 进入：仅事件回调里 `window.toggle_fullscreen()`。
- 退出（活动路径）：Esc/T/F/按钮，事件回调里 `toggle_fullscreen()`。
- 退出（关闭路径，可能无 window）：`after_quick_look` 置 `look_exit_pending`，`before_render` 用 `on_next_frame` 补一次 `toggle_fullscreen()`。保证"进入一次 = 退出一次"（`look_mode` 是唯一真值，pending 只由 Fullscreen 关闭产生）。
- 失活观察（explorer.rs:1352）与目录切换（:1854）关预览走同一收尾；全屏中切换窗口仍保持（播放中不关预览），符合现有策略。
- 模式切换按窗口实际状态判断（`window.is_fullscreen()`）：进入只在未全屏时 toggle，退出只在已全屏时 toggle，避免与其他路径重复切换。切标签页不会关 Quick Look：旧标签遗留的全屏由当前标签页的 Esc/F11 兜底退出（`escape()` 在 unwind 之后、`ToggleLookFullscreen` 在无视频分支），避免"无标题栏全屏且无法退出"的陷阱。

## 7. 测试钩子与测试

- `LookMode` 提供 `explorer_preview::look_mode_for_test()` 或 `Explorer::look_mode` 直接读（pub(crate)）。
- 底栏根加 `debug_selector("ql-footer")`（此前没有）。
- 测试平台 `Window::is_fullscreen()` 可读（test window 有 flag）；`window_bounds()` 恒 Windowed，不用它断言。
- 新增测试（`tests_preview_video.rs`）：
  1. `t_fills_the_window_and_gives_the_card_back`：T → `quick-look` bounds == 1200×800、`ql-footer` 无、`ql-name` 有；再 T → 原尺寸、footer 回。
  2. `f11_and_f_toggle_the_system_fullscreen`：`f` → `is_fullscreen()`、模式 Fullscreen；再 `f` → 假、模式 Normal；F11 同样。
  3. `the_mode_buttons_toggle_theater_and_fullscreen`：点按钮 bounds。
  4. `escape_unwinds_fullscreen_then_theater`：剧场→F（from_theater）→Esc→剧场→Esc→Normal→Esc→关闭。
  5. `double_click_switches_theater_without_playing_or_pausing`：click_count=1 then =2（simulate_event）→ 剧场开、`video_commands` 无净变化；单击 + advance 300ms → Play/Pause 正常。
  6. `closing_quick_look_in_fullscreen_leaves_it`：全屏中 Esc? 不，Space 关闭 → advance 到 ghost 结束 + 一帧 → `is_fullscreen()` 假。
- 现有 46 个测试默认 Normal，不受影响；`video_controls_size_for_test` 仍断言固定==绘制。

## 8. 涉及文件

- `crates/app/src/explorer.rs` — LookMode 字段、action/Binding、escape、按键字符、字段初始化。
- `crates/app/src/explorer_view.rs` — `before_render` pending 处理。
- `crates/app/src/explorer_preview.rs` — 模式操作、渲染、按钮、双击、`look_area`、尺寸、footer selector。
- `crates/app/src/assets.rs` + 4 个 SVG — 图标。
- `crates/app/locales/app.yml` — 4 键 × 7 语言。
- `crates/app/src/tests_preview_video.rs` — 新测试。
- `.trellis/spec/arke-app/backend/media-hosts.md` — 契约更新。
- `.changeset/*` — minor。
