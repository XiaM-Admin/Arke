# PRD — Quick Look 竖屏视频适配

## Goal

用空格打开 Quick Look 预览一条竖屏（纵向比例）视频时，画面应当以合适的大小、清晰地在窗口里显示，控制条不盖住画面本身；横屏视频与图片、PDF 等其他内容的表现保持不变。

## Background — 已确认的事实（代码证据）

### 快速查看卡片的形状固定为横版
- `look_card()`（`crates/app/src/explorer_preview.rs:4079`）宽、高分别取窗口的 `LOOK_SHARE = 0.88`（`:4371`），再各自封顶到 `theme::ql_max_w() = 1280` × `theme::ql_max_h() = 960`（`crates/app/src/theme.rs:390-392`，均经 `scaled_px`）。任何窗口下卡片都是横版。
- `look_stage()`（`:4091`）= 卡片减去标题栏 `h_bar`、底栏 `h_ctx` 与 2px 边线。
- 卡片尺寸在 `render_quick_look()`（`:3306`）里每次渲染从 `window.viewport_size()` 推导，不依赖内容；`video_frame_size()`（`:1369`）和 `look_area()`（`:4695`）用的是缓存字段 `self.screen.0`（`explorer_view.rs:3755` 刷新），两者在数值上一致。
- 入场动画 `motion::appear(card, "quick-look-card", ..)`（`:3359`）只在 id 变化或重新挂载时重放；卡片内部改宽高不会重放。

### 解码帧被强行缩进横版盒子，竖屏视频被降采样
- `sync_video_session()`（`:1301`）把整个 stage 的设备像素 `(stage.width*scale, stage.height*scale)` 作为 `VideoOpenOptions { max_w, max_h }` 传给播放器。
- 播放器子进程 `win_video.rs:314` 调 `fit_size(native_w, native_h, max_w, max_h)`（`video_host.rs:142`），按 `min(max_w/w, max_h/h)` 等比缩放后作为渲染目标纹理尺寸，再由 `MappedFrames::write_frame` 拷进共享内存。
- 共享内存槽按 `MAX_W=1920 × MAX_H=1080 × 4` 字节分配（`video_host.rs:38-42`），`write_frame`/`read_frame`（`:278`, `:323`）都拒绝 `width > MAX_W || height > MAX_H` 的帧。
- 结果：一条 1080×1920 的竖屏视频在 100% 缩放、1280×800 窗口下 stage ≈ 1126×(704−栏高)，被缩成约 **≤ 608×~620** 的帧；而在 2x 缩放的 4K 屏上，stage 可能有 ~2200 逻辑像素高，竖屏帧仍被 `MAX_H = 1080` 卡死，显示时放大约 2 倍，明显发虚。

### 控制条横跨 stage 底部
- `video_controls()`（`:3654`）经 `floating()`（`:4222`）放在 stage 底部 `s_12` 处，`left_0().right_0()`，内容居中并 `.occlude()`。横屏视频下画面两侧有空白，控制条落在空白里；竖屏视频下画面充满 stage 高度、宽度居中，控制条会直接盖在画面下沿。
- 控制条最小可用宽度约：播放键 + 38 + seek 200 + 38 + 静音键 + 音量 72 + 间距 ≈ 420 逻辑像素（`video_controls` 的各 `flex_none` 宽度）。

### 视频自身尺寸只有播放器知道
- `VideoEvent::Ready(VideoMeta { width, height, .. })` 在 `handle_video_event`（`:1481`）到达后写入 `VideoView.meta`；之前 Windows 的缩略图帧（poster）尺寸不等于视频尺寸（`explorer_preview.rs:2341` 注释明确）。
- 侧边预览面板（非 Quick Look）显示的是静帧，`preview_body` 用 `.aspect_ratio(frame_ratio)` + `ObjectFit::Contain`（`:2443`），面板宽度固定，竖屏静帧在那里本来就能完整显示，不在此任务范围。

### 测试与规范约束
- 现有测试 `video_host::tests::frames_fit_the_stage_without_upscaling`（`:931`）锁定 `fit_size` 的"不放大"行为；`quick_look_card_follows_the_window`（`explorer_preview.rs:5461`）锁定 `look_card`/`look_stage` 的数值；`a_written_frame_reads_back_whole`（`video_host.rs:851`）覆盖 `MappedFrames` 写读。
- `tests.rs` 的 `FakeShell::open_video_player` 记录 `VideoOpenOptions`；`tests_preview_video.rs::quick_look_starts_a_player_for_the_video` 断言 `max_w > 0 && max_h > 0`。
- 子进程测试替身 `video_host::tests::fake::Player` 用 `max_w.clamp(2, 64)` × `max_h.clamp(2, 36)` 作为帧尺寸（`video_host.rs:710`）。
- 规范 `.trellis/spec/arke-app/backend/media-hosts.md` 要求：`open_video_player` 只在后台线程调用；共享帧协议的任何改动必须同步更新该 spec。
- 用户可见改动需要 `.changeset/*.md`（英文 + zh-TW + zh-CN），由 `cargo xtask version` 生成 CHANGELOG。

## Requirements

### R1 卡片随视频比例变化（竖屏视频）
- Quick Look 显示的视频为纵向（`meta.height > meta.width`）时，卡片按视频比例收窄：高度仍取 `look_card` 的高度；宽度 = 画面宽 + 两侧留白，但不小于 [`look_hints_min_w`]（控制条与标题放得下），不超过 `look_card` 的宽度。
- 横屏、方形视频保持现状。
- `Ready` 到达前（Loading 阶段）保持当前横版卡片；到达后**直接**切换为竖版卡片，不做尺寸动画（见 Key Decisions D1）。
- ↑/↓ 在竖屏视频与横屏视频/图片之间切换时，卡片比例随每次 `Ready` 正确切换，无残留。

### R2 解码帧不再被横版盒子降采样
- 传给播放器的 `max_w × max_h` 应当与卡片（stage）留给画面的区域比例一致：竖屏卡片下为 `(画面宽, 画面高)` 的设备像素，而不是现在的 `(stage 宽, stage 高)` 横版盒子。
- 共享内存槽的字节上限不变（2 × 1920×1080×4），但 `fit_size`/`write_frame`/`read_frame` 的校验改为**面积约束**（`w × h ≤ MAX_W × MAX_H`，且每边不超过 `[2, MAX_SIDE]`），使 1080×1920 的帧可以原样传输。
- `fit_size` 继续遵守"不放大"原则。

### R3 控制条不遮挡竖屏画面
- 竖屏视频时，播放控制条不得覆盖画面像素：画面在 stage 内按 `ObjectFit::Contain` 居中且底部预留 [`pdf_pad_bottom`] 同等高度，控制条落在预留留白里。

### R4 其他内容不受影响
- 图片、PDF、幻灯片、文本、Markdown、归档、空状态的 Quick Look 卡片尺寸和布局与现状完全一致。
- 侧边预览面板不变。

### R5 测试与交付
- `fit_size` 单元测试覆盖竖屏与面积边界。
- `MappedFrames` 测试：1080×1920 能写入并读回；超过面积的被拒绝（`write_frame` 返回旧 seq，`read_frame` 不变化）。
- GPUI 测试（`tests_preview_video.rs`）：竖屏视频 `Ready` 后，`video_frame_size` 满足 `max_w < max_h`；卡片宽度小于横版；控制条 bounds 与画面 bounds 不相交；横屏视频的卡片尺寸与现状一致。
- 更新 `.trellis/spec/arke-app/backend/media-hosts.md` 中共享帧的约束描述。
- 添加 `.changeset` 文件（Fixes）。

## Acceptance Criteria

- AC1：在 1280×800、100% 缩放窗口对 1080×1920 的 mp4 按空格：`Ready` 后卡片为竖版（宽度 = stage 高度 × 9/16 + 留白，且 ≥ 控制条最小宽度），画面占满 stage 高度。
- AC2：同一场景下播放器收到的 `max_w × max_h` 满足 `max_w < max_h`，且 `fit_size(1080, 1920, max_w, max_h)` 的结果面积 ≥ 现状 608×620 的面积；2x 缩放屏上竖屏帧高度可达 1920 设备像素（`fit_size(1080, 1920, 1080, 1920) == (1080, 1920)`）。
- AC3：竖屏视频时 `ql-video-controls` 的 bounds 与 `ql-video` 画面 bounds 不相交（测试断言）。
- AC4：横屏视频、图片、PDF 的 Quick Look 卡片尺寸、`look_card`/`look_stage`/`fit_size` 现有单元测试全部不变并通过。
- AC5：↓/↑ 在竖屏视频与横屏视频之间切换，卡片比例随每次 `Ready` 正确切换，无残留。
- AC6：`cargo test -p arke-app`、`cargo clippy`、`cargo fmt --check` 全绿。

## Key Decisions

- **D1（已定，用户选择"按最优"）：`Ready` 到达时卡片从横版切到竖版不做尺寸动画。** 理由：切换发生在入场动画中或刚结束时，视觉上与"加载完成"一体；GPUI 中对居中的 deferred 卡片做宽高插值需把 `look_card` 变成动画驱动并同步所有从 `screen` 推导尺寸的地方（`video_frame_size`、`look_area`、`look_pdf_area`…），改动面与回归风险大；网络盘上 `Ready` 可能数秒后才到，突然动画反而突兀。入场 `motion::appear` 保持现状。

## Out of Scope

- 侧边预览面板中竖屏静帧的尺寸策略（现状已能完整显示）。
- 图片/PDF 的竖屏卡片适配（图片已有 fit-to-stage 逻辑，用户未提出）。
- 零拷贝 D3D11 渲染路径或帧率优化。
- 播放器支持更多编码格式。
