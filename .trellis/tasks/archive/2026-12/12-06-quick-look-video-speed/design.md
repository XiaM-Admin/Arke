# Design — Quick Look 视频倍速播放

## 1. 边界与改动面

| 文件 | 改动 |
| --- | --- |
| `crates/app/src/shell.rs` | `VideoCommand::SetRate(f64)`；`VideoEvent::Rate(f64)`；`VideoOpenOptions.rate: f64` |
| `crates/app/src/prefs.rs` | `video_rate()` / `set_video_rate()`（`AtomicU64` f64 bits，默认 1.0，clamp [0.25, 4.0]） |
| `crates/app/src/video_host.rs` | `Command::SetRate { rate }`；`Command::Open.rate`；`Event::Rate { rate }`；`Session::control` 映射；读线程映射；`run()` 透传；fake player 接受 `SetRate` |
| `crates/app/src/win_video.rs` | `Player::open` 收 `rate` 并 `SetPlaybackRate`；`Command::SetRate` 分支；`RATECHANGE` 事件 → `Event::Rate(GetPlaybackRate())`；`fill_metadata` 在 `Ready` 后回报一次实际倍速 |
| `crates/app/src/explorer_preview.rs` | `VideoView.rate`；`VideoSession.rate`（打开时用的值，用于 Starting 期间改速的补发）；`ControlsState.menu: Option<RateMenu>`；右键 handler；`video_rate_chip`；`render_video_rate_menu`；`set_video_rate`/`open_video_rate_menu`/`close_video_rate_menu`；`format_rate`；`video_controls_size()` 加宽 |
| `crates/app/src/explorer.rs` | `escape()` 先关倍速菜单；`toggle_quick_look`/`set_preview` 关菜单；`controls_are_busy()` 计入菜单打开 |
| `crates/app/src/explorer_view.rs` | `render_floating` 增加 `render_video_rate_menu` |
| `crates/app/src/tests.rs` | `video_commands_after_start` 兼容开头 `SetRate` |
| `crates/app/src/tests_preview_video.rs` | 新测试（见 §7） |
| `crates/app/locales/app.yml` | `preview.video_speed`（7 语言） |
| `.trellis/spec/arke-app/backend/media-hosts.md` | 契约与测试表更新 |
| `.changeset/` | minor |

不改动：`slider.rs`、`theme.rs`、`motion.rs`、`video_positions.rs`、`remote_shell.rs`（透传）、竖屏卡片布局（`look_card_for` 不变；控制条同一条，天然带芯片）。

## 2. 协议（宿主与 UI 之间）

```rust
// shell.rs
pub(crate) enum VideoCommand {
    Play, Pause, Seek(u64), SetVolume(f32), SetMuted(bool),
    SetRate(f64),               // 新增：播放倍速（1.0 = 原速）
}
pub(crate) enum VideoEvent {
    Ready(VideoMeta), State { .. }, Frame { .. }, Error(String),
    Rate(f64),                  // 新增：引擎实际生效的倍速
}
pub(crate) struct VideoOpenOptions {
    // ...现有字段
    pub(crate) rate: f64,       // 新增：打开即用的倍速（会话记忆）
}

// video_host.rs（JSON 行协议，snake_case 字段）
enum Command { Open { .., rate: f64 }, SetRate { rate: f64 }, .. }
enum Event   { .., Rate { rate: f64 } }
```

- `Player::open`：`Load` **之后** `engine.SetPlaybackRate(rate)`（实测 Load 会重置之前设的倍速）；失败仅记日志、继续按原速打开（非致命）。
- `Player` 记 `requested: f64`（Open 值，`SetRate` 命令更新）；`PLAYING` 时若 `GetPlaybackRate() != requested` 重新设置一次——实测 MF 在「加载期间预设倍速、随后 Play」时先报 `RATECHANGE(1.0)` 伪事件（实际按预设倍速播且不纠正），重新设置补出真实 `Rate` 回报。
- `handle`（win_video）：`MF_MEDIA_ENGINE_EVENT_RATECHANGE` → `emit(Event::Rate { rate: engine.GetPlaybackRate() })`；`fill_metadata` 在 `emit(Ready)` 后也回报一次 `GetPlaybackRate()`（打开时的值，或引擎实际采用的近似值）。
- UI 的"实际倍速"以 `VideoEvent::Rate` 为唯一真源：`VideoView.rate` 只在收到 Rate 时更新；`prefs` 只记录用户选择（供下次 Open）。
- Starting 期间（session.player 为 None）用户选择了新倍速：只写 prefs；`Ready` 处理里比较 `prefs::video_rate() != session.rate`，不同则先 `control(SetRate(rate))` 再按原逻辑 `Seek`/`Play`，并更新 `session.rate`。
- `video_commands_after_start`（tests.rs）：先剥离开头可选的 `SetRate(_)`，再按原有 `Play` / `Seek+Play` 规则剥离，保证既有键位/滑杆测试不受影响。

## 3. UI 状态

```rust
pub(crate) struct VideoView {
    // ...现有
    pub(crate) rate: f64,       // 引擎实际倍速；new() 用 prefs::video_rate() 播种
}
pub(crate) struct VideoSession {
    // ...现有
    rate: f64,                  // Open 时写入 options.rate
}
pub(crate) struct ControlsState {
    // ...现有
    pub(crate) menu: Option<RateMenu>,
}
pub(crate) struct RateMenu {
    /// 右键/芯片点击的位置（窗口坐标）；渲染时转屏幕坐标做 Anchor::At。
    position: Point<Pixels>,
    /// 独立 popup 窗口（同文本框编辑菜单）。
    popup: crate::popup::Single,
}
const RATE_PRESETS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
```

- `format_rate(rate) -> String`：`(rate * 100.).round() / 100.` 后 `format!("{r}×")` → `0.5× / 0.75× / 1× / 1.25× / 1.5× / 2×`（`×` 非 CJK，可作源码字面量）。
- `controls_are_busy()` 增加 `|| self.video_controls.menu.is_some()`（菜单开时不淡出）。

## 4. 菜单交互与渲染

### 打开
- `video_look` 的 stage 上挂 `on_mouse_down(MouseButton::Right)`（在 Unsupported 提前返回之后）：`stop_propagation()` + `open_video_rate_menu(e.position, cx)` + `touch_controls(cx)`。
- 芯片：`on_mouse_down(MouseButton::Left)`（子元素先于 bar 收到、`stop_propagation`）：同样 `open_video_rate_menu(e.position, cx)`。
- `open_video_rate_menu`：仅当 `PreviewBody::Video` 且非 `Unsupported`；`menu = Some(RateMenu { position, popup: Single::new() })`；notify。

### 渲染（`render_floating` 中新增一层，`&mut self`）
- 仿 `TextInput::render_menu`：`popup.ensure(|| Anchor::At(to_screen(window, position)), owner→menu.popup, |this| panel, on_close→close, window, cx)`。
- panel：`Role::Menu` + `occlude` + `min_w(scaled_px(160.))` + `overlay` 背景 + `elev_menu` 阴影；6 行：
  - 行 id `("ql-video-rate", ix)`，`debug_selector` → `ql-video-rate-{label}`；
  - `.a11y_menu_item(label, true, checked, false)`；左槽 `Icon::Check`（当前实际倍速，误差 < 0.005）否则空槽；
  - `.on_click(crate::popup::listener_in(owner, ... set_video_rate(rate, cx)))`；
  - 进场用 `motion::menu_enter()` + `fade_in`（同编辑菜单）。
- scrim：全窗 `deferred + occlude`，左/右键按下都关闭菜单并 `stop_propagation`，priority 10（覆盖 Quick Look veil 的 2）。

### 选择/关闭
- `set_video_rate(rate)`：`prefs::set_video_rate`；有 player 则 `control(SetRate)` 且更新 `session.rate`；关菜单；`touch_controls`。`VideoView.rate` 等引擎 `Rate` 事件回填（不在 UI 侧乐观改写，菜单/芯片永远显示实际值）。
- `close_video_rate_menu() -> bool`：取走 menu、notify、若指针不在卡片上重启隐藏倒计时。
- `Explorer::escape`：最前面 `if self.close_video_rate_menu(cx) { return; }`。
- `toggle_quick_look`/`set_preview`：关 Quick Look 或换文件时一并关菜单。

## 5. 控制条芯片
- `video_controls` 依次追加（音量滑块之后）：芯片 `div`：
  - `.debug_selector(|| "ql-video-rate-chip")`、`a11y_button(preview.video_speed)`、`tooltip`；
  - `h(h_ctl_sm)`、`px(s_8)`、`rounded(R_FULL)`、`hover(wash)`、`cursor_pointer`；
  - 文本 `format_rate(view.rate)`。
- `video_controls_size()` 宽度追加 `scaled_px(56.) + s_2()`（芯片 + 间距；56 实测可容最宽标签 `0.75×`/`1.25×`），高度不变；竖屏 `video_bar_room()` 不变。
- 芯片位于 `.occlude()` 的 pill 内：点击不触发 stage 的播放/暂停；press 内 `stop_propagation` 不会启动 bar 拖动。

## 6. 时序与"适配"
- 新视频：`sync_video_session` 构造 `VideoOpenOptions { rate: prefs::video_rate(), .. }` → 宿主 `Player::open` 应用 → `Ready` → UI 回 `Seek?/Play`；芯片初值 = prefs，`Rate` 事件校准。
- 任一档位：`GetCurrentTime` 是媒体时间，进度、seek、续播（`video_positions`）、`Ended` 全部与 1× 相同，无需倍速换算。帧限流 33 ms（墙钟）与状态 250 ms 不变。
- MF 非 1× 的音频行为（变调/静音）不承诺（用户明确不要求不变调）；实测结果记入 spec「已知表现」。
- 倍速不写入 `settings.json`；不进导出。

## 7. 测试设计
- `tests_preview_video.rs`（都持 `VIDEO_PREFS` 锁并复原 1.0）：
  1. `right_click_shows_the_speed_menu`：右键 `ql-video` → `open_popups` 恰 1 个；6 行；`ql-video-rate-1` 行带勾（通过行内容/`checked` 可读状态或 debug 断言）。
  2. `choosing_a_speed_sends_it_and_is_kept`：点 `ql-video-rate-1.5` → `video_commands() == [SetRate(1.5)]`（after_start）、prefs = 1.5、菜单关；`send_video(Rate(1.5))` → 芯片文本 `1.5×`；换视频 `video_opens()[1].rate == 1.5`。
  3. `changing_speed_while_starting`：Starting 时选 2× → `send Ready` → 命令序列 `[SetRate(2.0), Play]`。
  4. `rate_event_follows_the_engine`：`send_video(Rate(0.75))` → 芯片 `0.75×`；菜单勾选 0.75。
  5. `escape_closes_the_menu_first`：菜单开 → Esc → 菜单关、`quick_look` 仍开；再 Esc → 关 Quick Look。
  6. `unsupported_video_has_no_speed_menu`；`a_portrait_video_takes_a_speed`（竖屏卡右键画面区）；`the_chip_opens_the_menu`。
- `video_host.rs::tests::set_rate_round_trips`：`Command::SetRate { rate: 1.5 }` serde 编码/解码；fake `command` 接受不 panic（可顺带记 `rate` 字段）。
- `explorer_preview::tests::format_rate_*`：0.5/1/1.5/2 文案。
- `tests.rs`：`video_commands_after_start` 更新（无独立测试；由既有预览测试覆盖）。
- spec 更新：`media-hosts.md` §2 Signatures、§3 Contracts（rate prefs/open/echo/菜单）、§4 错误矩阵、§6 测试表。

## 8. 风险与回滚
- **MF 拒绝某档位/音频异常**：不致命——打开失败回 1×，`Rate` 事件让 UI 诚实显示；实测定性后记 spec。
- **popup 菜单在测试中的可发现性**：沿用编辑菜单的 `popup::open_popups` + `debug_bounds` 模式，风险低。
- **控制条宽度变化波及拖动/夹取测试**：尺寸函数单点修改，既有测试对比"绘制尺寸 == 固定尺寸"，应随函数自动一致；跑整组 `tests::preview_video::` 验证。
- 回滚：改动集中在四层枚举与一个 UI 模块；去掉 `rate` 字段与菜单即回原状，无数据格式变更（settings.json 不动）。
