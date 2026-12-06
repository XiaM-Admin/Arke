# Design — Quick Look 音量浮层（GPUI）

## 1. 规格 → GPUI 映射

| 用户规格（Web 语义） | GPUI 实现 |
| --- | --- |
| `.volume-control { position: relative }` | 图标包装 `div().relative().size(h_ctl)`（新 `ql-video-volume`），内含原 `ghost_button("ql-video-mute")` |
| `.volume-panel { position:absolute; left:50%; bottom:calc(100% + 8px); translateX(-50%) }` | 浮层外层 `div().absolute().bottom(h_ctl + s_6).left((h_ctl - panel_w)/2).w(panel_w)`；翻下时改 `top(h_ctl + s_6)` |
| `transform: translateY(4px→0); opacity 0→1; 150ms ease-out` | `motion::appear(panel, id, 0., ±NUDGE)`：外层定位不动，内部面板 `slide_in` 只动 `top` 偏移和 opacity（motion.rs 约定：bottom/right 定位的元素要动子元素） |
| 收起 120–180ms ease-in | `motion::leave(panel, id, 0., ∓NUDGE)`（`EXIT=120ms`，`slide_out` 淡出+下移；ghost 被 `inert` 覆盖层挡住指针） |
| `pointer-events: none` | 浮层只在 `open || closing` 时挂载；closing 时 ghost 是 inert；滑条 canvas 用 `live` 参数二重保险 |
| hover 延迟 120ms / 收起延迟 250ms | `video_controls.volume` 里的 `open_task/close_task`（`cx.spawn` + `background_executor().timer`，置 `None` 即取消），沿用 `hide_task` 模式 |
| 共享命中区（图标+浮层） | 图标包装 `on_hover` 与浮层 `on_hover` 分别置 `icon_hovered/panel_hovered`；两者任一为真或 `video_volume_drag` 为真则不收起。6px 间隙由 250ms 延迟跨越 |
| 拖动时 thumb 12px、显示 65% | `slider.rs::volume_slider` 读 `dragging` Cell 画 10/12px 圆点；浮层顶部 18px 行在拖动时显示 `format!("{:.0}%")`（`fs_11`，`text_muted`），否则空行保持布局 |
| 点击轨道跳转 / 拖动 | 与横向滑条同一套 `window.on_mouse_event`：`MouseDown` 在 bounds 内 → `dragging=true` + `slide(fraction)` + `stop_propagation`；`MouseMove` 按住时连续 `slide`；`MouseUp` 结束并回调 `OnRelease` |
| 上=增大 | 纵向映射 `fraction = ((track_bottom - y) / track_h).clamp(0,1)`；填充从 thumb 中心画到轨道底部 |

## 2. 状态

`explorer_preview.rs`：

```rust
#[derive(Default)]
pub(crate) struct VolumePanel {
    open: bool,
    closing: bool,
    icon_hovered: bool,
    panel_hovered: bool,
    open_task: Option<gpui::Task<()>>,
    close_task: Option<gpui::Task<()>>,
    fade_task: Option<gpui::Task<()>>,
    wheel: f32, // 像素滚轮的格数累积
}
```

挂在 `ControlsState.volume`（新字段）。`controls_are_busy()` 已含 `video_volume_drag`，不改。

状态迁移：

```
Closed --icon hover(true), 120ms 计时到期--> Open
Open   --icon/panel 都离开, 250ms 计时到期, 未拖动--> Closing --EXIT--> Closed
Closing--icon hover(true)--> Open（立即，忽略延迟）
任意   --开始拖动/指针在浮层上--> 取消 close_task
Open/Closing --begin_hiding_controls / stop_video_session--> Closed（任务清零）
```

方法（`impl Explorer`，`explorer_preview.rs`）：

- `volume_icon_hovered(bool)`：true → 取消 close/fade；closing 直接重开，未开则起 120ms 开计时；false → 取消开计时，`schedule_volume_close`。
- `volume_panel_hovered(bool)`：同上（true 时取消 close；false 时排收起）。
- `schedule_volume_close`：`icon_hovered || panel_hovered || video_volume_drag.get()` → return；起 250ms 任务。
- `begin_closing_volume_panel`：再校验一次后 `open=false, closing=true, notify`；`!motion::enabled()` → 直接 `closing=false`；否则 `fade_task = spawn(EXIT → closing=false, notify)`。
- `volume_slider_released`：`touch_controls` + 若指针不在图标/浮层则排收起。
- `volume_wheel(&ScrollEvent)`：`Lines(p)→p.y`，`Pixels(p)→y/48` 累积取整；`volume += whole*0.05` clamp；`set_video_volume` + `touch_controls`；始终 `stop_propagation`。
- `stop_video_session` / `begin_hiding_controls`：`self.video_controls.volume = VolumePanel::default()`（drop 取消定时器）。

## 3. UI 结构（`video_controls` 内）

底栏子元素变为：play、时间、seek、时间、**音量控件（图标包装+浮层）**、倍速 chip。

```text
video_controls_size = s_2*2 + h_ctl*2 + scaled(38+200+38+56) + s_2*5   // 去 72 与一个间隙
```

音量控件（`fn volume_control(...) -> AnyElement`）：

```text
div #ql-video-volume .relative .size(h_ctl) .flex_none
    .on_hover(icon) .on_scroll(wheel)
  ├─ ghost_button("ql-video-mute", icon, true, tip, toggle)   // 原按钮原语义
  └─ (open||closing) 浮层定位外层 .absolute .bottom|top(h_ctl+s_6) .left(centered) .w(panel_w)
       └─ motion::appear/leave( 面板 )
            面板 .w(panel_w) .pt(s_4) .pb(s_6) .flex_col .items_center
                 .rounded(r_8) .border_1 .border_color(line()) .bg(alpha(overlay, .94)) .shadow(elev_2())
                 .on_hover(panel) .on_scroll(wheel)
              ├─ 百分比行 #ql-video-volume-pct .h(18) .fs_11 .text_muted（拖动时才有文字）
              └─ 滑条包装 #ql-video-volume-slider .w_full
                   └─ slider::volume_slider(volume, live, video_volume_drag, on_slide, on_release)
```

- `live = open && !closing`；`motion::leave` 分支的 ghost 不再可交互。
- 图标选择：`muted → VolumeMute`；`volume==0 → VolumeOff`；`volume<0.5 → VolumeLow`；否则 `Volume`。tooltip：可听 → `preview.video_mute`；静音或 0 → `preview.video_unmute`。
- 展开方向：`float && current_controls_origin(cx).y < panel_h + gap` → 翻下（向下时 `slide_in` 的 dy 取 `-NUDGE`）；竖屏（`float=false`）恒向上。`current_controls_origin` 从 `floating_controls` 抽出（stage、固定尺寸、`dragged/设置 (0.5,1)` → `controls_placement`），两处共用避免逻辑漂移。

## 4. 垂直滑条（`slider.rs::volume_slider`）

```rust
pub(crate) fn volume_slider(
    fraction: f32,
    live: bool,
    dragging: Rc<Cell<bool>>,
    on_slide: OnSlide,
    on_release: OnRelease,
) -> impl IntoElement + Styled
```

- 固定高 `scaled_px(88.)`；宽度由 caller（浮层内 `w_full`）。上/下各留 6px 行程余量（旋钮半径内缩）。
- 轨道：3px 宽居中圆角，`wash_strong`；填充：从拇指中心到轨道底部，`signal`。
- 拇指：外圈 `overlay` + 1px `line_strong`（环径 10/拖动 12），内心点 `signal`（5/6）——与横向滑条同一视觉语言，尺寸按规格缩小。
- 事件：`live` 为 false 直接忽略；按下取 `(bottom - y)/h`，拖动继续（可越界，clamp）；`MouseUp` 无论位置都结束拖动并 `on_release`；事件内 `stop_propagation`（与横向一致，底栏拖动/画面点击不会误触）。
- 不做键盘；滑条无 a11y（与 seek 滑条一致）。

## 5. 图标与偏好

- `assets.rs` icons 宏增加 `VolumeLow => "volume-low"`、`VolumeOff => "volume-off"`；新增两个 16×16 stroke SVG（喇叭路径复用，low 保留一道弧，off 只有喇叭）。
- `prefs.rs`：
  - `VIDEO_LAST_NONZERO: AtomicU32`，默认 `0.5`；`video_last_nonzero()` / `set_video_last_nonzero(v)`（finite 且 >0）。
  - `set_video_volume`：clamp 后 `<0.001 → 0`、`>0.999 → 1`；`v >= 0.05` 时更新 last nonzero。
  - `VOLUME_STEP: f32 = 0.05`（滚轮一格与 lastNonZero 下限共用）。
- `toggle_video_mute` 重写：
  - `muted || volume == 0` → 先 `set_video_volume(last_nonzero)`（发 `SetVolume`），若原本 `muted` 再 `set_video_muted(false)` + `SetMuted(false)`。
  - 否则 → `set_video_last_nonzero(volume)`、`set_video_muted(true)`、`SetMuted(true)`。
  - 末尾 `touch_controls` + `notify`。
- `set_video_volume` 不变（notify + SetVolume），拖到 0 不自动静音。

## 6. 边界与风险

- **卡片裁剪**：`quick-look` 卡片 `overflow_hidden`；浮层在 stage 上方放不下时翻下（阈值 = 浮层高 + 6px 间隙），避免被卡片裁掉。
- **occlude**：pill `.occlude()` 只覆盖 pill 自身矩形，浮层是其子元素、绘制在后，命中链正常；浮层外的视频点击不受影响（未挂载时无 hitbox）。
- **hover 链**：GPUI 默认 `HitboxBehavior::Normal`，祖先 hitbox 保留在 `mouse_hit_test.ids`，所以图标包装的 `on_hover` 在按钮子元素之上仍会触发。
- **滚轮**：stage 的 capture 层对视频普通滚轮不消费；浮层/图标在 bubble 阶段处理并停止传播。像素滚动累积避免半格抖动。
- **底栏淡出**：浮层打开时指针在卡片内，卡片 hover 保持；若两者状态错位（如键盘关卡片），`begin_hiding_controls` 重置浮层。
- **拖动越界**：拖动中指针离开卡片仍由 `video_volume_drag` 保持底栏与浮层；松手回调排收起。
- **测试动画关闭**：`motion::enabled()` 在测试为 false，`appear` 直接挂载、`leave` 只留 120ms 静态 ghost，测试用 `advance_clock(250ms + EXIT + margin)` 跨过。

## 7. 涉及文件

- `crates/app/src/prefs.rs` — lastNonZero、音量阈值、`VOLUME_STEP`。
- `crates/app/src/slider.rs` — `volume_slider` 垂直实现。
- `crates/app/src/explorer_preview.rs` — VolumePanel 状态、hover/滚轮/收起方法、volume_control/panel UI、尺寸公式、origin 抽取、teardown 重置。
- `crates/app/src/assets.rs` + `assets/icons/volume-low.svg`、`volume-off.svg` — 图标。
- `crates/app/src/tests_preview_video.rs` — 新测试与 M 测试期望更新。
- `.trellis/spec/arke-app/backend/media-hosts.md` — 契约更新。
- `.changeset/<new>.md` — minor 变更说明（中英三语按仓库格式）。
