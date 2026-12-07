# PRD — Quick Look 视频：剧场模式与全屏模式

## Goal

视频在 Quick Look 里除默认卡片外，再提供两种更大的观看形态：

- **剧场模式**：Quick Look 卡片铺满整个窗口（窗口本身不最大化），纯黑背景，保留顶栏（文件名/操作），隐藏底部键位提示。
- **全屏模式**：窗口进入真·系统全屏（无边框覆盖整屏），卡片铺满，控制条浮层照常；退出后回到进入前的形态。

入口（用户选定"1+3"）：视频控制条两个图标按钮、T/F 快捷键、双击视频画面切剧场、F11 全屏。Esc 逐级退出：全屏 → 剧场 → 关闭 Quick Look。

## Background — 已确认的代码事实

- Quick Look 卡片由 `render_quick_look` 构建（`explorer_preview.rs:3695`），尺寸 = `look_card_for(viewport, portrait_fit)`（88% 窗口、带边距与最大尺寸），圆角 `r_12`、`elev_3`、`overflow_hidden`；顶栏 `quick_look_header`、底栏 `quick_look_footer`（键位提示 + 位置，无 debug selector）、中间 `quick_look_middle`（`ql-stage`）。
- `look_area()`（`:5753`）用自由函数 `look_stage(viewport)` 反推舞台尺寸；`look_card_for` 是 `pub(crate)`，被测试 `look_card_for_test` 使用。
- 关闭：`toggle_quick_look`（`:2210`）设置 `quick_look=false`，经 `motion::Leaving` 生成 `closing_quick_look` ghost，`after_quick_look` 在淡出后收尾；`close_quick_look` 多处调用，有些回调没有 `Window`（如激活观察、目录切换）。
- 窗口全屏：GPUI `Window::toggle_fullscreen()`（`third_party/gpui-pre/src/window.rs:6907`）与 `Window::is_fullscreen()`（`:3118`）；`workspace.rs:3459` 已把 `WindowBounds::Fullscreen` 当最大化处理。测试平台 `toggle_fullscreen` 只翻一个 flag，`window_bounds()` 恒为 Windowed，但 `is_fullscreen()` 可读。
- 键位：列表 `key_context("FileList")` 的 `actions!` 在 `explorer.rs:133`，`bind_keys` 在 `:196`；Esc 是 `Escape` action（`escape()` `:4051`）；纯字符键（P/K/M/←/→）在 `on_list_key_down`（`:4491`）里先于 typeahead 处理。
- 画面单击 = `video_look` 末尾的 `.on_click(toggle_video_playback)`（`:4109`）；GPUI `ClickEvent::Mouse(MouseClickEvent{down,up})` 二者的 `down/up.click_count` 可用，Windows 平台按系统 `GetDoubleClickTime` 计数。
- 图标 `icons!` 宏 `assets.rs:39`；locale `crates/app/locales/app.yml` 每键 7 语言（en/zh-TW/zh-CN/de/es/pt-BR/ja）。
- 视频帧分辨率在打开时按 `video_frame_size()`（stage 长边）告知 host，host 不放大；全屏可能放大既有帧，属可接受限制（不重开播放器）。

## Requirements

### R1 剧场模式（窗口内铺满）

- 卡片尺寸 = 整个 viewport（无外边距、方角、无阴影）；顶栏保留；底栏（键位提示）隐藏。
- 舞台 = viewport − 顶栏 − 1px hairline；竖屏视频仍用"画面 + 下方控制条留白条"布局；横屏仍用浮动控制条。
- 退出（T / Esc / 双击）恢复原卡片尺寸与底栏，无动画跳变（同帧重排）。

### R2 全屏模式

- 用 `window.toggle_fullscreen()` 进入真·系统全屏；卡片同样铺满（顶栏保留、底栏隐藏）。
- 再次 F/F11/按钮退出 → `toggle_fullscreen()` 回退，恢复进入前形态（普通或剧场）。
- 全屏进入/退出不重开视频播放器；既有帧可被放大（记录为已知限制）。

### R3 入口与状态机

状态 `LookMode { Normal, Theater, Fullscreen { from_theater } }`（Quick Look 级，跨条目保留，关闭后复位）：

- **按钮**：视频控制条新增"剧场""全屏"两个 ghost 按钮（id `ql-video-theater`、`ql-video-fullscreen`），图标随状态切换（进入/退出两套 tooltip 文案）；底栏固定宽度公式加两个 `h_ctl` 和两个 `s_2`。
- **T**：Normal↔Theater；Fullscreen → 退出全屏到 Theater。仅在 `quick_look && has_active_video_preview()` 时接管，先于 typeahead。
- **F**：Normal/Theater → Fullscreen（记住来源）；Fullscreen → 返回来源形态。条件同 T。
- **F11**：新增 `ToggleLookFullscreen` action，绑定 `f11`（FileList context），与 F 同一处理；无 Quick Look 视频时不消费。
- **双击视频画面**：切剧场（Normal↔Theater；Fullscreen → 退出全屏到 Theater）。单击播放/暂停延迟 300ms 判别双击：双击到达时取消待定单击；若单击已执行（慢速双击），用一次补偿 toggle 还原播放状态，净效果只切模式。
- **Esc 优先级**：倍速菜单（现有）→ 全屏退出 → 剧场退出 → 关闭 Quick Look → 原列表行为。

### R4 关闭与边界

- 全屏中关闭 Quick Look（Space/Esc/导航切换/失活）：淡出 ghost 保持铺满；淡出结束后通过 `window.on_next_frame` 退出系统全屏；模式复位 Normal。
- 淡出中被 Space 重开：保持原模式（全屏仍在）。
- 失活关预览（暂停/结束）同样走上述收尾。
- 切换条目不改模式；非视频条目仍可用 Esc 退出模式（按钮/双击只在视频出现）。

### R5 工程要求

- 不新增 CJK 字面量；4 个新 locale 键 × 7 语言：`preview.video_theater`、`preview.video_theater_exit`、`preview.video_fullscreen`、`preview.video_fullscreen_exit`。
- 全部用主题 token；新图标按现有 16px/1.3 stroke 风格：`theater.svg`、`theater-exit.svg`、`fullscreen.svg`、`fullscreen-exit.svg`。
- `media-hosts.md` 补充模式契约；changeset（minor）。

### R6 测试

- T：卡片 = viewport（1200×800 测试窗口）、底栏隐藏、顶栏在；再 T 复原（尺寸与底栏）。
- F 与 F11：`window.is_fullscreen()` 为真、`look_mode` = Fullscreen；退出恢复来源形态。
- 按钮：点 `ql-video-theater` / `ql-video-fullscreen` 的 debug bounds 生效。
- Esc 逐级：全屏 → 剧场（来源）→ 普通 → 关闭。
- 双击画面切剧场且 net 播放状态不变（视频命令为空或 Play/Pause 成对）；单击 300ms 后照常播放/暂停。
- 关闭全屏中的 Quick Look：淡出后 `is_fullscreen()` 为假（advance clock + run_until_parked）。
- 现有 preview_video 46 个测试不回归；fmt/clippy/全量测试同前基线。

## Acceptance Criteria

- AC1：视频 Quick Look 中按 T 或双击画面，卡片铺满窗口、底栏消失、顶栏保留；再按 T / Esc 复原。
- AC2：按 F 或 F11 或点全屏按钮进入真·系统全屏并铺满；退出回到进入前形态，窗口恢复原 bounds。
- AC3：Esc 顺序为 倍速菜单 → 全屏 → 剧场 → 关闭；全屏中关闭预览不会把应用留在全屏。
- AC4：单击画面仍能在 300ms 内播放/暂停；双击画面只切剧场，不改变播放状态（含慢速双击的补偿还原）。
- AC5：按钮图标/提示随状态变化，4 个新文案键齐全 7 语言；规格与 changeset 更新；测试与静态检查全绿（已知环境失败除外）。
