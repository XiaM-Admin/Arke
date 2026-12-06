# Implement — Quick Look 竖屏视频适配

执行顺序按"底层契约 → UI 尺寸 → UI 布局 → 端到端 → 交付物"。每一步末尾的命令必须通过再进下一步。

## 0. 前置

- [ ] `python ./.trellis/scripts/task.py start` 已执行（status → `in_progress`），再动代码。
- [ ] 读 `.trellis/spec/arke-app/backend/media-hosts.md`（共享帧协议与线程规则）、`.trellis/spec/arke-app/backend/quality-guidelines.md`。
- [ ] 基线：`cargo nextest run -p arke-app -E 'test(video_host) | test(tests_preview_video) | test(quick_look)'` 全绿（记录用时）。

## 1. 共享帧：面积约束（`video_host.rs`）

- [ ] 在 `MAX_W`/`MAX_H` 下方新增：
  ```rust
  /// The longest side a frame may have.
  const MAX_SIDE: u32 = MAX_W;
  /// The pixels a frame may have: a 1920 × 1080 landscape frame and a 1080 × 1920 portrait one
  /// both fit.
  const MAX_AREA: u64 = MAX_W as u64 * MAX_H as u64;
  /// Whether a frame of this size fits a slot (an area limit, so either orientation is fine).
  const fn fits(width: u32, height: u32) -> bool { .. }
  ```
  文档注释风格与现有常量一致（"Frames are fitted inside this…"）。
- [ ] `fit_size`：按 design §3.2 重写。保留"不放大、保留奇数边"的早返回，新增 `fits` 条件；缩放后若 `!fits` 再按面积 `sqrt` 缩放；最后 `fits` 兜底循环（各减 2）。
- [ ] `write_frame`、`read_frame`：`width > MAX_W || height > MAX_H` → `!fits(width, height)`。
- [ ] `open()`：`max_w: options.max_w.clamp(1, MAX_W)` → `options.max_w.max(2).min(MAX_SIDE)`，`max_h` 同理。
- [ ] 扩 `frames_fit_the_stage_without_upscaling`：
  - `fit_size(1080, 1920, 1126, 1126)` → `(632, 1126)` 左右（偶数，比例 9:16，面积 ≤ MAX_AREA）；精确值在实现时以 `fits` 为准写死。
  - `fit_size(1080, 1920, 1920, 1920) == (1080, 1920)`。
  - `fit_size(3840, 2160, 1920, 1920) == (1920, 1080)`。
  - `fit_size(2160, 3840, 1920, 1920) == (1080, 1920)`。
- [ ] 新增 `fit_size_never_exceeds_the_slot`：对 `w, h ∈ {1,2,3,7,16,100,1079,1080,1081,1920,1921,2000,3840,4000}²` 全组合 + `max_w/max_h ∈ {1,2,100,640,1126,1920,4400}` 断言 `fits(result)`。
- [ ] 新增 `a_portrait_frame_fits_a_slot`：`write_frame(1080, 1920, ..)` 读回 `(1080, 1920)`；`write_frame(1921, 1080, ..)` 与 `(1081, 1920, ..)` 返回未变的 `write_seq` 且 `read_frame` 仍给出上一帧。`pixels` 缓冲区 1080×1920×4 ≈ 8 MB，用 `vec![0u8; ..]`，测试耗时 < 100 ms。
- [ ] 验证：`cargo nextest run -p arke-app -E 'test(video_host)'`。

**回滚点 A**：此步独立可提交（`fix(video): frames fit a slot by area…`），若 UI 步骤受阻可单独落地。

## 2. 卡片尺寸（`explorer_preview.rs`）

- [ ] 新增自由函数 `portrait_fit(body: &PreviewBody) -> Option<(u32, u32)>`（紧邻 `look_card`，`Video` 且 `meta.height > meta.width > 0`）。
- [ ] 新增 `video_bar_room() -> Pixels = theme::h_ctl() + theme::s_4() + theme::s_8()`（紧邻 `pdf_pad_bottom`，注释说明为何不复用它）。
- [ ] 新增 `look_card_for(viewport, fit) -> Size<Pixels>`，规则见 design §2.2；`look_card(viewport)` 改为一行委托 `look_card_for(viewport, None)`。
- [ ] `render_quick_look`：`let size = look_card_for(viewport, portrait_fit(&preview.body));`。**不改** `motion::appear` 的 id。
- [ ] `video_frame_size()`：按 design §2.5 改为长边正方形。
- [ ] 单测（`explorer_preview.rs` 底部 `mod tests`，紧邻 `quick_look_card_follows_the_window`）新增 `a_portrait_video_gets_a_tall_card`：
  - `look_card_for(1280×800 viewport, Some((1080, 1920)))`：height == `look_card(..).height`；`look_hints_min_w() <= width < look_card(..).width`。
  - `Some((1920, 1080))`、`Some((1, 1))`、`None` 三者都 == `look_card(viewport)`。
  - 极小窗口 300×300：`width <= look_card(viewport).width`。
- [ ] 验证：`cargo nextest run -p arke-app -E 'test(explorer_preview::tests)'`。

## 3. 竖屏 stage 布局（`explorer_preview.rs`）

- [ ] 从 `video_controls` 抽出 `video_controls_bar(view, cx) -> gpui::Stateful<gpui::Div>`：现有 `floating(div().id("ql-video-controls")…)` 的 `div` 部分（含 `.occlude()` 以外的 pill 样式——`occlude`/圆角/阴影/背景/`h_ctl + s_4` 当前在 `floating()` 里；按 design §4.1，这些样式**搬到** `video_controls_bar`，`floating()` 的 pill 包装改为只做定位 + 居中）。
  - 注意 `floating()` 还被 `page_controls`、`zoom_chip`、`doc_zoom_chip` 使用：它们依赖 `floating` 提供的样式。为不动它们，**保留** `floating()` 原样，让 `video_controls_bar` 自带一份等价样式（`occlude`、`rounded(R_FULL)`、`bg(overlay)`、`shadow(elev_float)`、`text_size(fs_12)`、`text_color(text_muted)`、`h(h_ctl + s_4)`、`p(s_2)`、`gap(s_2)`）。两处相同样式是刻意的：`floating` 服务四种 pill，抽公共会扩大改动面。在 `video_controls_bar` 的 doc 注释里写明"与 `floating()` 的 pill 同款样式，竖屏留白条不走绝对定位"。
- [ ] `video_look`：按 design §4.1。竖屏 → `flex_col`：`ql-video-picture`（`flex_1 min_h_0 flex items_center justify_center`）+ `ql-video-bar`（`flex_none h(video_bar_room()) flex items_center justify_center`）。横屏路径逐字节不变。
  - `cursor_pointer` / `on_click` / `video_notice` 的挂载点保持在 `stage` 上（竖屏留白条上的点击也被 `occlude` 的 pill 吃掉，与现状一致）。
- [ ] 验证：`cargo nextest run -p arke-app -E 'test(tests_preview_video) | test(tests_quick_look)'`（此时新布局尚无测试，只确认无回归）。

## 4. 端到端 GPUI 测试（`tests_preview_video.rs`）

- [ ] `a_portrait_video_gets_a_tall_card`：
  - `folder(vec![file("clip.mp4", 4096)], cx)`（1200×800 或测试默认窗口），`down space`，`wait_until(video_player_ready_for_test)`。
  - 断言 `shell.video_opens[0].1` 的 `max_w == max_h` 且 `> 0`。
  - `shell.send_video(VideoEvent::Ready(meta_portrait(1080, 1920)))`（新增 helper，或扩 `meta()` 加宽高参数）。
  - `cx.run_until_parked()`；`let card = cx.debug_bounds("quick-look")`：`card.size.width < card.size.height`；`card.size.width >= look_hints_min_w()`（通过 `crate::explorer_preview::look_hints_min_w` 若可见，否则用 `scaled_px(640.)`）。
  - `let picture = cx.debug_bounds("ql-video-picture")`、`let bar = cx.debug_bounds("ql-video-bar")`：`bar.origin.y >= picture.origin.y + picture.size.height`（不重叠），`bar.size.height ≈ video_bar_room()`。
- [ ] `a_landscape_video_keeps_the_wide_card`：同样流程，`Ready(meta(90_000))`（1280×720）→ `card.size.width == look_card(viewport).width && card.size.height == look_card(viewport).height`（用 `crate::explorer_preview::look_card(cx.viewport?)`；若 viewport 不易取，断言 `width > height` 且与 `tests_quick_look` 中 `ql-stage` 的横版尺寸一致即可）。`ql-video-bar` **不存在**（`debug_bounds(..).is_none()`），`ql-video-controls` 存在。
- [ ] `stepping_between_portrait_and_landscape_resizes_the_card`：`folder(vec![file("a.mp4"), file("b.mp4"), file("c.png")])`，依次 `down space` → Ready(竖) → 竖版；`down` → 等新 player → Ready(横) → 横版；`down` → 图片 → 横版且无 `ql-video`。每次用 `wait_until(cx, &view, .., |v| v.video_player_ready_for_test())` + `video_meta` 区分。
- [ ] 验证：`cargo nextest run -p arke-app -E 'test(tests_preview_video)'`。

## 5. 全量验证

- [ ] `cargo fmt --all`
- [ ] `cargo lint`（= `cargo clippy --locked --workspace --all-targets -- -D warnings`）
- [ ] `cargo nextest run --workspace`
- [ ] `typos` 与 `cargo shear`（若本机已安装）
- [ ] 手动：在 1280×800 窗口对一条真实竖屏 mp4 按空格，确认卡片收窄、画面清晰、控制条在画面下方留白里；↑/↓ 切到横屏视频卡片回横版。

## 6. 交付物（Phase 3）

- [ ] `.changeset/<unix-ts>-quicklookportraitvideo.md`：`default: patch`，Fixes 文案（en / zh-TW / zh-CN），可用 `cargo xtask change patch "..." --zh-TW "..." --zh-CN "..."` 生成。
- [ ] 更新 `.trellis/spec/arke-app/backend/media-hosts.md` §3 "Shared frames" 一句（design §8）。
- [ ] Conventional Commit：`fix(preview): Quick Look shapes the card for a portrait video`，正文说明面积约束与不做动画的决定。
- [ ] `python ./.trellis/scripts/task.py archive`。

## 风险文件与回滚点

| 文件 | 风险 | 回滚 |
| --- | --- | --- |
| `video_host.rs` `fit_size`/`write_frame`/`read_frame` | 面积约束若算错会越界写共享内存 | 保留 `src.len() >= stride*height` 二次校验；步骤 1 可独立提交/revert |
| `explorer_preview.rs` `look_card` | 4 处调用方（`render_quick_look`、`look_stage`、测试×2） | 签名不变、`None` 分支逐字节等价；`quick_look_card_follows_the_window` 守住 |
| `explorer_preview.rs` `video_controls` 抽样式 | 横屏 pill 外观变化 | 横屏仍走 `floating()`，样式不变；竖屏另有一份等价样式 |
| `explorer_preview.rs` `video_frame_size` | 横屏帧从 `(1126,620)` 变 `(1126,633)` | 画面 `Contain`，无可见差异；若介意可在 `fit_size` 后再按 stage 夹，但没必要 |

## 审查门

- 步骤 1 后：`fit_size_never_exceeds_the_slot` 必须穷举通过，再进 UI。
- 步骤 3 后：横屏 GPUI 测试（现有 12 个 `tests_preview_video`）全部不变通过，再写新测试。
- 步骤 5 全绿后才能进 Phase 3。
