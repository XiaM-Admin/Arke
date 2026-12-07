# Implement — Quick Look 视频剧场/全屏

## 0. 前置

- [ ] `python ./.trellis/scripts/task.py start .trellis/tasks/12-07-quick-look-video-theater-fullscreen`
- [ ] 基线：`cargo test -p arke-app -- --test-threads=1 tests::preview_video:: > target/theater_before.log 2>&1`（46 通过）

## 1. 图标与文案

- [ ] `theater.svg` / `theater-exit.svg` / `fullscreen.svg` / `fullscreen-exit.svg`（16×16，stroke 1.3）。
- [ ] `assets.rs` icons 宏注册 `Theater`、`TheaterExit`、`Fullscreen`、`FullscreenExit`。
- [ ] `app.yml` 四键 × 7 语言：`preview.video_theater(_exit)`、`preview.video_fullscreen(_exit)`。
- [ ] `cargo check -p arke-app`。

## 2. 状态与渲染

- [ ] `LookMode`（Normal/Theater/Fullscreen{from_theater}）+ `immersive()`。
- [ ] Explorer 字段 `look_mode`、`look_exit_pending`、`video_click`（初始化）。
- [ ] `toggle_look_theater` / `toggle_look_fullscreen` / `unwind_look_mode`。
- [ ] `render_quick_look`：fill 尺寸、方角/无阴影、隐藏 footer（加 `ql-footer` selector）、ghost 保持。
- [ ] `look_area()`/新增 `look_stage_fill`：fill 时 viewport − h_bar − 1。
- [ ] `after_quick_look` 复位 + pending；`before_render` 的 `on_next_frame(toggle_fullscreen)`。
- [ ] `cargo check -p arke-app`。

## 3. 入口

- [ ] `video_controls`：速度 chip 后加两个按钮；图标/提示随模式；`video_controls_size` 加 `h_ctl*2 + s_2*2`。
- [ ] `on_list_key_down`：视频分支加 t/f。
- [ ] `actions!` + `bind_keys` + handler：`ToggleLookFullscreen`（f11）。
- [ ] `escape()`：倍速菜单后插入 `unwind_look_mode`。
- [ ] 双击：`video_picture_clicked` + `PICTURE_CLICK_DELAY=300ms` + 补偿逻辑；`stop_video_session` 清 `video_click`。
- [ ] `cargo check -p arke-app`。

## 4. 测试 `tests_preview_video.rs`

- [ ] T 铺满/复原（尺寸、ql-footer、ql-name）。
- [ ] F/F11 → `is_fullscreen`；退出回来源。
- [ ] 按钮点按。
- [ ] Esc 逐级（全屏→剧场→普通→关闭）。
- [ ] 双击切剧场且播放状态净值不变；单击延迟后照常。
- [ ] 全屏中关闭预览 → ghost 后 `is_fullscreen` 假。
- [ ] `cargo test -p arke-app -- --test-threads=1 tests::preview_video:: > target/theater_after.log 2>&1`。

## 5. 收尾

- [ ] `cargo fmt --all`；`cargo clippy -p arke-app --tests` 仅剩 tests_tabs.rs 基线。
- [ ] 全量 app 测试（日志；已知环境失败 12 项）。
- [ ] `media-hosts.md` 模式契约 + changeset（minor，三语）。
- [ ] 按用户先前节奏：实现完成先汇报验收，提交/发布等指示。
