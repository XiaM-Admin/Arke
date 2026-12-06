# PRD — Quick Look 视频倍速播放

## Goal

空格预览（Quick Look）里的视频支持选择播放倍速：**在视频画面上右键**弹出倍速菜单（0.5× / 0.75× / 1× / 1.25× / 1.5× / 2×），点选即生效；倍速在整个会话内记住（换视频沿用、重启回 1×，与音量/静音同层级）；控制条上显示当前倍速并可点击打开同一菜单。每个档位下播放/暂停/拖动定位/结束重播/续播都必须正常。

## Background — 已确认的事实（代码证据）

### 播放链路（无倍速概念，需贯穿四层）
- UI 状态：`VideoView`（`explorer_preview.rs:335`）有 `poster/live/meta/state/position_ms`，无倍速字段；`VideoUiState` 5 态（`:376`）。
- 命令：`VideoCommand { Play, Pause, Seek(u64), SetVolume(f32), SetMuted(bool) }`（`shell.rs:831`），`VideoPlayerHandle::control` 单向发送（`shell.rs:861`）。
- 宿主：`video_host.rs` 的 `Command`（serde JSON，`Session::control` 映射 `:442`）→ `--video-host` 进程 `run()` 循环（`:611`）→ `win_video::Player::command`（`win_video.rs:216`）→ `IMFMediaEngine`。打开时 `Command::Open` 携带 `autoplay/volume/muted/frames`（`video_host.rs:68`），`Player::open`（`win_video.rs:143`）设置音量/静音后 `Load`。
- 事件：`Event::{Ready, State, Frame, Error}`（`video_host.rs:93`）→ 读线程映射（`:471`）→ `VideoEvent`（`shell.rs:842`）→ `handle_video_event`（`explorer_preview.rs:1503`）。`Ready` 时 UI 回答 `Seek(p)` + `Play`（`:1523`）——"打开时先静音开始、由 UI 决定从哪播"的契约。
- 引擎能力：`windows` 0.62 有 `IMFMediaEngine::SetPlaybackRate(f64)` 与 `GetPlaybackRate()`，事件 `MF_MEDIA_ENGINE_EVENT_RATECHANGE`（=20）已存在。

### 控制条与菜单机制（可复用）
- 控制条 pill（`video_controls`，`:3889`）：播放键 / 时间 / 200px seek / 总时长 / 静音 / 72px 音量；尺寸固定为 `video_controls_size()`（`:4801`），横屏浮动可拖（`ControlsState`，`:410`），竖屏在留白条里。
- 淡出：`on_hover(false)` → `CONTROLS_LINGER`（1.5 s）→ `Shown::Hiding → Hidden`；`controls_are_busy()`（`:3819`）是"不淡出"开关（暂停/拖滑块/拖条）。
- 弹出式菜单先例：文本框右键菜单（`text_input.rs` `EditMenu`/`show_menu`/`render_menu:1455`/`menu_panel:1510`）——`popup::Single` 独立窗口 + `Anchor::At(screen)` + 全窗 scrim（priority 10）关闭；测试用 `popup::open_popups` + `debug_bounds` + `simulate_click`（`tests_text_input_menu.rs`）。
- 图标 `Icon::Check`（`assets.rs:134`）；菜单行 a11y `a11y_menu_item(label, enabled, checked, highlighted)`（`a11y.rs:220`）。
- Esc 处理在 `Explorer::escape`（`explorer.rs:4051`）：先关 view options/sort options，再关 Quick Look。

### 约束
- UI 源码禁裸 CJK 字面量（用 `\u{}` 转义）；每个 `t!` key 需在 `crates/app/locales/app.yml` 的 7 种语言里齐全（en/zh-TW/zh-CN/de/es/pt-BR/ja）。
- 用户可见变化需要 `.changeset`（`cargo xtask change minor ...`，含 zh-TW / zh-CN）。
- FakeShell 记录 `video_opens`（path+options）与 `video_commands`；`video_commands_after_start`（`tests.rs:365`）剥离开头的 `Play` 或 `Seek+Play`，新增启动命令要同步。
- 测试命令：`cargo test -p arke-app --bin arke -- <filter> --test-threads=1`（无 --lib、无 nextest）；已知环境失败清单见项目记忆，勿追。

## Requirements

### R1 右键倍速菜单
- 在 Quick Look 视频的**画面区域**（横屏整块 stage、竖屏画面区，含控制条上方）右键 → 在指针处弹出倍速菜单（独立 popup 窗口，可超出卡片）。
- 菜单 6 行：`0.5× / 0.75× / 1× / 1.25× / 1.5× / 2×`；当前实际倍速一行带勾选。
- 点选一行：立即生效、关闭菜单；点菜单外（左键或右键）关闭菜单；`Esc` 关闭菜单（Quick Look 保持打开；再按 Esc 才关 Quick Look）。
- `Unsupported` 视频（无播放器）不弹菜单。
- 菜单打开期间控制条不淡出；关闭后若指针不在卡片上则重新开始 1.5 s 倒计时。

### R2 倍速生效链路
- `VideoCommand::SetRate(f64)` → 宿主 `Command::SetRate { rate }` → `engine.SetPlaybackRate(rate)`。
- **让新视频沿用会话倍速**：`VideoOpenOptions.rate` 参与 `Command::Open`，`Player::open` 在 `Load` **之后**应用（实测：Load 会把之前设的倍速重置回 1×，之后设才生效；打开即暂停，所以仍在首次 Play 前）；这样启动命令序列不变。
- Starting 阶段（播放器还没就绪）用户改了倍速：`Ready` 时若会话倍速与打开时不一致，先补发 `SetRate` 再 `Seek`/`Play`。
- `SetPlaybackRate` 失败不致命（继续按原速播）；宿主把引擎实际倍速回报给 UI（`RATECHANGE` → `Event::Rate` → `VideoEvent::Rate(f64)`），芯片与菜单勾选以实际值为准。打开时 `Ready` 之后也回报一次实际倍速。实测 MF 在「加载期间预设了倍速、随后 Play」时会先发一个 `RATECHANGE(1.0)` 伪事件（实际仍按预设倍速播、且不纠正）：宿主在 `PLAYING` 时若 `GetPlaybackRate()` 与请求值不一致就重新设置一次，补出真实的 `Rate` 回报。

### R3 控制条显示当前倍速
- 控制条末尾加倍速芯片（文本如 `1×`、`1.5×`、`1.25×`），tooltip「播放速度」；点击芯片在点击处打开同一菜单。
- 竖屏留白条里的控制条同样有该芯片；`video_controls_size()` 固定宽度同步加宽（chip + gap），保持"先放后测"的拖动/夹取契约。
- 倍速为 1× 时芯片也显示（便于发现该功能），文案与菜单一致。

### R4 适配不同倍速
- 任意档位下：播放、暂停/继续、拖动 seek（媒体时间轴）、进度/时长显示、播完 `Ended`、重播从 0、关闭时记录续播位置、重新打开续播——全部与 1× 一致。
- 位置与时长始终是**媒体时间**，不做倍速换算；帧限流（33 ms）与状态上报（250 ms）无需改动。
- **不要求**变速不变调（用户已确认不选）；MF 引擎在非 1× 下的音频行为以实测为准，作为已知表现记录在 spec，不作为验收失败项。

### R5 会话内记忆
- `prefs.rs` 新增 `video_rate() -> f64` / `set_video_rate(f64)`：`AtomicU64` 存 f64 bits，默认 1.0，clamp 到 `[0.25, 4.0]`；**不写 settings.json**（与 `video_volume`/`video_muted` 平级，进程会话内有效）。
- 打开新视频读它（`VideoOpenOptions.rate`）；菜单选择写它。

### R6 测试与交付
- GPUI 测试（`tests_preview_video.rs`，沿用 `VIDEO_PREFS` 互斥锁保护进程级 prefs）：
  - 右键画面弹出菜单（popup 窗口存在，6 行，1× 勾选）。
  - 选 1.5× → `VideoCommand::SetRate(1.5)`、prefs 更新、菜单关闭。
  - `VideoEvent::Rate(1.5)` → 芯片文本 `1.5×`、菜单勾选跟随。
  - 下一个视频 `video_opens` 的 `options.rate == 1.5`。
  - Starting 期间改倍速 → `Ready` 后先发 `SetRate` 再 `Play`。
  - Unsupported 视频右键无菜单；竖屏视频同样可右键；芯片点击也能开菜单。
  - 菜单打开时 Esc 只关菜单不关 Quick Look；点菜单外关闭菜单。
- `video_host.rs`：`Command::SetRate` JSON round-trip；fake player 接受该命令不 panic。
- `format_rate`（0.5→"0.5×"、2.0→"2×"）单元测试。
- 更新 `.trellis/spec/arke-app/backend/media-hosts.md`（命令/事件/打开选项/prefs/菜单契约/测试表）。
- `.changeset` minor（英文 + zh-TW + zh-CN）。

## Acceptance Criteria

- [ ] AC1：空格预览视频时，右键画面任意位置弹出倍速菜单，当前倍速带勾；Unsupported 视频不弹。
- [ ] AC2：选 1.5× 后宿主收到 `SetRate(1.5)`，芯片显示 `1.5×`，播放明显变快；再打开另一个视频仍是 1.5×。
- [ ] AC3：0.5× 与 2× 下暂停/继续、拖动进度、播完重播、Esc 关闭后重开续播均正常。
- [ ] AC4：菜单打开时 Esc 先关菜单；点菜单外关闭；菜单开时控制条不淡出。
- [ ] AC5：竖屏视频右键/芯片均可用；控制条宽度含芯片，拖动/夹取/双击复位不回归。
- [ ] AC6：`cargo fmt --check`、触及文件 clippy（-D warnings，可沿用既有 `too_many_lines` 豁免）、`cargo test -p arke-app --bin arke -- --test-threads=1 tests::preview_video:: video_host::` 全绿，非新增失败。

## Key Decisions（用户已确认）

- D1 档位：0.5 / 0.75 / 1 / 1.25 / 1.5 / 2 六档。
- D2 记忆：会话内记住（与音量/静音一致），不落 settings.json。
- D3 「适配不同倍速」= 各档位播放机制正确 + 控制条显示当前倍速；不做变速不变调。
- D4 菜单形态：仿文本框编辑菜单的独立 popup 窗口（`popup::Single` + scrim），鼠标操作 + Esc；不做方向键导航（超出本次范围）。
