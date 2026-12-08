# Implement — Quick Look 横屏视频卡片贴合比例

## 1. 代码

- [x] `explorer_preview.rs`：新增 `video_fit(body)`（任意方向的已知尺寸）。
- [x] `look_card_for` 重写为“竖屏保持 / 横屏方形贴合 stage”，更新文档注释。
- [x] `render_quick_look`：`fit = video_fit(&preview.body)`（仅非 immersive），传给 `look_card_for`。
- [x] `portrait_fit` 保留给 `video_look` 的竖屏布局；`look_card_for` 不再用它做唯一判据。
- [x] 检查 `video_frame_size` / `refresh_video_frame_size`：无需改（普通 stage 申请，卡片变小不放大）。

## 2. 测试

- [x] 更新 `a_portrait_video_gets_a_tall_card` 的横屏/方形断言（不再等于 plain）。
- [x] 新增 4:3（更窄）与 21:9（更矮）的 `look_card_for` 断言。
- [x] `tests_preview_video.rs` 新增横屏 UI 用例：`Ready(1280×720)` 后 `look_bounds` 的 stage 比例贴合；4:3 卡宽 < plain。
- [x] 全量跑 `cargo test -p arke-app`（至少 preview / quick_look / video 过滤），修受影响的既有断言。

## 3. 验证命令

```powershell
cargo fmt --check
cargo test -p arke-app preview
cargo test -p arke-app quick_look
cargo clippy -p arke-app --all-targets -- -D warnings  # 或按改动文件看无新增警告
```

## 4. 文档与发布

- [x] 更新 `.trellis/spec/arke-app/backend/media-hosts.md` 的卡片尺寸规则（Quick Look 段落）。
- [x] 新增 `.changeset/<timestamp>-quicklooklandscapecardfit.md`（英文 + zh-TW + zh-CN）。
- [x] 按 Trellis 流程：`task.py start` → 实现 → 测试 → spec → commit → `task.py archive`。

## 5. 风险点

- 卡片变矮后控制条 room 变小：`controls_placement` clamp 已有；小窗口手动确认。
- 16:9 视频的卡片尺寸变化可能影响既有 UI 测试的固定数值；以 stage 比例断言为准，不写死像素。
