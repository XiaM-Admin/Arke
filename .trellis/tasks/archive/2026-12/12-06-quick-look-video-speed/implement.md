# Implement — Quick Look 视频倍速播放

顺序：prefs → 协议（shell/video_host/win_video）→ UI 状态与命令 → 菜单与芯片 → 测试 → 交付。
每步独立可验证；建议一个 step 一个 commit（如按仓库习惯 squash 也行，遵循用户节奏）。

## 0. 前置

- [ ] `task.py start` 已执行（本文件写好后，等用户审阅计划再 start）。
- [ ] 读 `.trellis/spec/arke-app/backend/media-hosts.md` 与 `.trellis/spec/guides/cross-layer-thinking-guide.md`。
- [ ] 基线：`cargo test -p arke-app --bin arke -- --test-threads=1 tests::preview_video::` 全绿（已知环境失败除外）。

## 1. prefs（独立小步）

- [ ] `prefs.rs`：`static VIDEO_RATE: AtomicU64 = AtomicU64::new(1.0f64.to_bits());`
- [ ] `pub(crate) fn video_rate() -> f64`：`f64::from_bits(...)`，clamp `[0.25, 4.0]`，非有限值回 1.0。
- [ ] `pub(crate) fn set_video_rate(rate: f64)`：有限则 clamp 后存 bits（doc：会话内记忆，与音量/静音同级，不写 settings.json）。
- [ ] 验证：`cargo check -p arke-app --bin arke`。

## 2. 协议层

### 2.1 `shell.rs`
- [ ] `VideoCommand::SetRate(f64)`（doc：引擎实际可能校正，事件回报）。
- [ ] `VideoEvent::Rate(f64)`。
- [ ] `VideoOpenOptions.rate: f64`（doc：打开即用倍速；与 prefs 一致）。

### 2.2 `video_host.rs`
- [ ] `Command::SetRate { rate: f64 }`；`Command::Open` 加 `rate: f64`。
- [ ] `Event::Rate { rate: f64 }`。
- [ ] `open()`：`Command::Open { .., rate: options.rate }`。
- [ ] `Session::control`：`VideoCommand::SetRate(rate) => Command::SetRate { rate }`。
- [ ] 读线程：`Event::Rate { rate } => tx.send(VideoEvent::Rate(rate)).is_ok()`。
- [ ] `run()`：`Command::Open { .. } | Command::Close | ...` 分支把 `SetRate { rate }` 传给 `player.command(Command::SetRate { rate })`（现有 `Ok(command) => player.command(command)` 已覆盖，确认 `Open` 的 match 解构要加字段 `rate: _`）。
- [ ] fake `Player`：`command` 接受 `SetRate`（存 `rate` 字段可选，或忽略）；`open(...)` 忽略 rate 参数（保持现有行为）。
- [ ] 测试 `set_rate_round_trips`：encode `Command::SetRate { rate: 1.5 }` → 解码等值（仿现有 Seek 用例）。

### 2.3 `win_video.rs`
- [ ] `Player::open` 签名加 `rate: f64`（在 `volume, muted` 旁）；`Load` **之后** `engine.SetPlaybackRate(rate)`（Load 会重置之前设的倍速），失败 `log::info!` 后继续。
- [ ] `Player.requested: f64` 记录最后请求的倍速；`PLAYING` 时若 `GetPlaybackRate()` 不一致则重设一次（MF 会给伪 `RATECHANGE(1.0)`）。
- [ ] `command()`：`Command::SetRate { rate } => { self.requested = rate; let _ = self.engine.SetPlaybackRate(rate); }`（失败保持原速）。
- [ ] `handle()`：`event == MF_MEDIA_ENGINE_EVENT_RATECHANGE` → 读 `GetPlaybackRate()` → `emit(Event::Rate { rate })`。
- [ ] `fill_metadata()`：`emit(Ready)` 后追加一次 `Event::Rate`（`GetPlaybackRate()`）。
- [ ] `video_host::run()` 调用 `Player::open(&path, max_w, max_h, rate, volume, muted, frames)` 同步。
- [ ] 验证：`cargo check -p arke-app --bin arke`；`cargo test -p arke-app --bin arke -- --test-threads=1 video_host::`。

## 3. UI 状态与命令

- [ ] `VideoView` 加 `pub(crate) rate: f64`；`VideoView::new` 用 `crate::prefs::video_rate()` 播种。两处构造（poster 与失败回退）自动带。
- [ ] `VideoSession` 加 `rate: f64`；`sync_video_session` 构造 `VideoOpenOptions { rate: crate::prefs::video_rate(), .. }` 并记入 session。
- [ ] `handle_video_event`：
  - `VideoEvent::Rate(rate)` → `view.rate = rate`；`cx.notify()`。
  - `Ready` 分支：在 `Seek/Play` 前，若 `prefs::video_rate()` 与 `session.rate` 差 > 0.005 → `player.control(SetRate(prefs_rate))`，`session.rate = prefs_rate`（注意借用顺序：先读 session.rate 再拿 player）。
- [ ] `set_video_rate(rate)`：写 prefs；`video_player()` 存在则 `control(SetRate(rate))` 且更新 `session.rate`；`close_video_rate_menu`；`touch_controls`。
- [ ] `format_rate(rate)` 自由函数 + 单元测试。
- [ ] `tests.rs::video_commands_after_start`：开头若有 `VideoCommand::SetRate(_)` 先移除，再走原 Play/Seek+Play 剥离。

## 4. 菜单

- [ ] `ControlsState` 加 `pub(crate) menu: Option<RateMenu>`；`RateMenu{ position, popup: Single }`。
- [ ] `open_video_rate_menu(position, cx)`：guard（`quick_look`、`PreviewBody::Video`、非 `Unsupported`）；`menu = Some(RateMenu{ position, popup: Single::new() })`；`touch_controls`；notify。
- [ ] `close_video_rate_menu(cx) -> bool`：take + notify；`!hovered` 时 `start_hide_countdown`。
- [ ] `controls_are_busy()`：`|| self.video_controls.menu.is_some()`。
- [ ] `video_look`：stage 在 Unsupported 早退之后挂 `.on_mouse_down(MouseButton::Right, ...)`：`e.position` 开菜单、`touch_controls`、`stop_propagation`。
- [ ] `render_video_rate_menu(&mut self, window, cx) -> Option<AnyElement>`（放 explorer_preview，`render_floating` 数组里 `render_quick_look` 之后调用）：
  - guard `menu.is_some()`；`popup.ensure(Anchor::At(to_screen(position)), owner, panel, on_close, window, cx)`；
  - panel：`Role::Menu`、`occlude`、`min_w(scaled_px(160.))`、`py(s_4)`、`rounded(r_12)`、`bg(overlay)`、`shadow(elev_menu)`、`menu_enter+fade_in`；
  - 6 行（`RATE_PRESETS`）：check 槽（`Icon::Check`，当前实际倍速）、label `format_rate`、`a11y_menu_item(label, true, checked, false)`、`debug_selector(move || format!("ql-video-rate-{label}"))`、`listener_in(owner, ... set_video_rate)`；hover `wash`，当前行 `wash_strong` 可选；
  - scrim：全窗 deferred + `occlude`，左/右键按下 → `close_video_rate_menu` + `stop_propagation`，priority 10（本地常量 `RATE_MENU_PRIORITY`）。
- [ ] `explorer.rs::escape`：最前 `if self.close_video_rate_menu(cx) { return; }`。
- [ ] `toggle_quick_look`/`set_preview`（含 `stop_video_session` 侧）关闭菜单。

## 5. 控制条芯片

- [ ] `video_controls`：音量滑块后加芯片（见 design §5）：文本 `format_rate(view.rate)`、`a11y_button(t!("preview.video_speed"))`、tooltip、`ql-video-rate-chip`、左键按下开菜单（此时没有 window？`on_mouse_down` listener 带 window，事件有 position）。
- [ ] `video_controls_size()` 宽度 `+ scaled_px(56.) + s_2()`（实测芯片最宽 52，留 4 余量）。
- [ ] `app.yml` 加 `preview.video_speed`（en: Playback speed；zh-TW: 播放速度；zh-CN: 播放速度；de: Wiedergabegeschwindigkeit；es: Velocidad de reproducción；pt-BR: Velocidade de reprodução；ja: 再生速度）。
- [ ] 验证：`cargo test -p arke-app --bin arke -- --test-threads=1 tests::preview_video::`（先跑既有，确认芯片加宽不破坏拖动/夹取/竖屏）。

## 6. 新测试（tests_preview_video.rs）

- [ ] `right_click_shows_the_speed_menu`（6 行 + 1× 勾选）。
- [ ] `choosing_a_speed_sends_it_and_is_kept`（SetRate + prefs + 芯片 `1.5×` via `send_video(Rate)` + 下一视频 `options.rate`）。
- [ ] `changing_speed_while_starting`（Ready 前选 2× → `[SetRate(2.0), Play]`）。
- [ ] `rate_event_moves_check_and_chip`。
- [ ] `escape_closes_the_menu_first`。
- [ ] `unsupported_video_has_no_speed_menu`。
- [ ] `a_portrait_video_takes_a_speed` + `the_chip_opens_the_menu`。
- [ ] 全部测试持 `VIDEO_PREFS` 互斥锁并在结尾 `set_video_rate(1.0)` 复原。
- [ ] 验证：`cargo test -p arke-app --bin arke -- --test-threads=1 tests::preview_video::`

## 7. 收尾与交付

- [ ] spec：更新 `media-hosts.md`（§2 签名、§3 契约：rate 会话 prefs / Open.rate / RATECHANGE 回报 / 菜单与芯片 / Starting 补发；§4 错误矩阵加 2 行：SetPlaybackRate 失败、菜单开时 Esc；§6 测试表加新测试）。
- [ ] `.changeset`：`cargo xtask change minor "Videos in Quick Look play at 0.5×–2×; right-click the video (or the speed chip) to change speed" --zh-TW "快速預覽影片可 0.5×–2× 倍速播放；在影片上按右鍵（或點速度徽章）即可切換" --zh-CN "快速预览视频可 0.5×–2× 倍速播放；在视频上右键（或点速度徽章）即可切换"`。
- [ ] `cargo fmt`。
- [ ] `cargo clippy -p arke-app --all-targets -- -D warnings`（仅关注自己的文件；`tests_tabs.rs` 的既有 `too_many_lines` 是基线，不修）。
- [ ] 全量相关测试：`cargo test -p arke-app --bin arke -- --test-threads=1 tests::preview_video:: video_host:: settings:: > $TEMP/video_speed_test.log 2>&1`，按日志里 `test result:` 判断（勿信尾部 echo/管道状态）。
- [ ] 手工验证（真实视频，GUI）：右键菜单 6 档；1.5× 明显变快；芯片/勾选正确；0.5×、2× 下暂停/拖动/播完重播/重开续播正常；记录 MF 非 1× 音频表现（变调/静音与否）写进 spec 的「已知表现」。

## 8. 回滚点

- 每步后 `cargo check`；协议层（步骤 2）如与 fake/测试冲突，先回退协议再动 UI。
- 无数据格式变更（settings.json 不动），回滚为纯代码 revert。
