# Implement — Quick Look 音量浮层

顺序：偏好 → 图标 → 垂直滑条 → 浮层状态/UI → 测试 → 验证 → 规格/changeset。

## 0. 前置

- [ ] `python ./.trellis/scripts/task.py start .trellis/tasks/12-07-quick-look-volume-popover`
- [ ] 基线（日志文件，不用管道）：`cargo test -p arke-app -- --test-threads=1 tests::preview_video:: > target/test_volume_before.log 2>&1`
- [ ] 读 `media-hosts.md` 的 Prefs / 控制条 / 测试契约段落。

## 1. 偏好 `crates/app/src/prefs.rs`

- [ ] `VOLUME_STEP: f32 = 0.05`（公开给预览模块用）。
- [ ] `static VIDEO_LAST_NONZERO: AtomicU32`，默认 `0.5f32.to_bits()`；`video_last_nonzero()`、`set_video_last_nonzero(v)`（finite 且 >0 才写）。
- [ ] `set_video_volume`：clamp；`< 0.001 → 0`；`> 0.999 → 1`；`>= VOLUME_STEP` 时写 last nonzero。
- [ ] 验证：`cargo check -p arke-app`。

## 2. 图标 `crates/app/src/assets.rs` + `assets/icons/`

- [ ] `volume-low.svg`：16×16，喇叭路径 + 一道弧（`M11 6a3 3 0 0 1 0 4`）。
- [ ] `volume-off.svg`：16×16，只有喇叭路径（无弧、无斜杠）。
- [ ] `icons!` 宏加 `VolumeLow => "volume-low"`、`VolumeOff => "volume-off"`（放在 `Volume`/`VolumeMute` 旁，注释更新为视频控制三态）。
- [ ] 验证：`cargo check -p arke-app`。

## 3. 垂直滑条 `crates/app/src/slider.rs`

- [ ] `pub(crate) fn volume_slider(fraction, live: bool, dragging: Rc<Cell<bool>>, on_slide: OnSlide, on_release: OnRelease) -> impl IntoElement + Styled`。
- [ ] 画：3px 轨道（`wash_strong`，圆角）居中；填充到拇指（`signal`）；拇指外圈 `overlay`+`line_strong` 环（10/拖动 12）、内心 `signal`（5/6）；上下各 6px 行程余量。
- [ ] 纵向映射：`fraction = ((bottom - y) / travel).clamp(0,1)`；按下跳转、按住拖动、松开 `on_release`（都只在 `live` 时；事件 `stop_propagation`）。
- [ ] 高度 `scaled_px(88.)`，宽度由调用方；`cursor_pointer()`。
- [ ] 验证：`cargo check -p arke-app`。

## 4. 浮层状态与 UI `crates/app/src/explorer_preview.rs`

- [ ] `struct VolumePanel`（`open/closing/icon_hovered/panel_hovered/open_task/close_task/fade_task/wheel`），`ControlsState.volume: VolumePanel`（Default）。
- [ ] 常量：`VOLUME_OPEN_DELAY=120ms`、`VOLUME_CLOSE_DELAY=250ms`、`VOLUME_PANEL_W=scaled(28)`、`VOLUME_TRACK_H=scaled(88)`、`VOLUME_PCT_H=scaled(18)`、gap=`s_6`。
- [ ] hover/收起状态机方法（`volume_icon_hovered`、`volume_panel_hovered`、`schedule_volume_close`、`begin_closing_volume_panel`、`volume_slider_released`）。
- [ ] `volume_wheel(&ScrollEvent)`：Lines/48px 累积取整，`±VOLUME_STEP/格`，`touch_controls` + `stop_propagation`。
- [ ] `volume_control(icon, tip, below, cx)`：包装 `relative/size(h_ctl)` + `on_hover/on_scroll` + `ghost_button("ql-video-mute")` + 条件浮层。
- [ ] `volume_panel(live, below, cx)`：定位外层 + `motion::appear/leave` + 百分比行 + `volume_slider`。
- [ ] `video_controls`：删 72px 滑条与一个间隙；静音按钮换成 `volume_control`；图标按三态+tips；`below` 来自 `float && origin.y < panel_h + gap`。
- [ ] 抽 `current_controls_origin(cx)`（`floating_controls` 复用，行为不变）。
- [ ] `toggle_video_mute`：可听 → 记录+静音；静音或 0 → `SetVolume(last)`（原本静音再加 `SetMuted(false)`）。
- [ ] `video_controls_size()`：`s_2*2 + h_ctl*2 + scaled(38+200+38+56) + s_2*5`，更新注释。
- [ ] `stop_video_session`、`begin_hiding_controls`：重置 `video_controls.volume`。
- [ ] 验证：`cargo check -p arke-app`。

## 5. 测试 `crates/app/src/tests_preview_video.rs`

- [ ] 帮助函数：图标/浮层/滑条 bounds、advance 到开/关。
- [ ] `hovering_the_speaker_opens_the_volume_panel`：悬停图标 → 120ms 后浮层在（底栏未淡出窗口内）；移出卡片 → 250ms+EXIT 后消失，底栏仍在。
- [ ] `dragging_volume_keeps_the_panel_open`：开浮层、按下滑条、指针移出卡片 + 1.5s+ → 浮层仍在；松手 + 250ms+EXIT → 消失。
- [ ] `clicking_the_speaker_mutes_and_restores`：锁 prefs；设 volume=0.7、非静音 → 点图标 → `SetMuted(true)`、`video_muted()`；再点 → `SetVolume(0.7)`（+`SetMuted(false)`）、`video_volume()==0.7`；复位。
- [ ] `dragging_to_zero_and_clicking_restores`：滑条拖到最下 → volume 0、非静音；点图标 → 恢复 last nonzero（由 0.7 记录）；复位。
- [ ] `wheel_on_the_speaker_turns_the_volume`：设 0.5，悬停图标上发 `ScrollEvent`（Lines +1 / -1）→ 0.55 / 0.45（容差比较）；复位。
- [ ] `m_toggles_the_mute_the_next_video_inherits` 期望改为：首次 `SetMuted(true)`；再次 `SetVolume(设定值)` + `SetMuted(false)`。
- [ ] 验证：`cargo test -p arke-app -- --test-threads=1 tests::preview_video:: > target/test_volume.log 2>&1`，读日志。

## 6. 收尾验证

- [ ] `cargo fmt --all`；`git diff --stat` 检查无意外文件。
- [ ] `cargo clippy -p arke-app --tests > target/clippy_volume.log 2>&1`，与基线（`tests_tabs.rs` 已知项）对比无新增。
- [ ] 全量 app 测试（日志）；已知环境性失败（app 12 项）按 test-workflow 记忆单独重跑确认。
- [ ] `media-hosts.md`：音量浮层契约（三态图标、lastNonZero 5% 下限、hover 延迟、滚轮步进、翻下规则）。
- [ ] 新 changeset（`cargo xtask change minor ...` 三语）。
- [ ] 不提交；把改动、测试结果与遗留风险汇报给用户等待验收。

## 回滚点

- 每步后 `git status` 留观；任一测试红先回到该步修复，不带病进入下一步。
- 浮层翻下若实现复杂度过高风险高，可先只保留向上（PRD AC5 降级需用户确认）。
