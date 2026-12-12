# CAD 空格预览：放大清晰与 MTEXT 竖排

## Goal

修复 12-12-cad-preview 归档时列为 Non-Goal 的“深度缩放清晰重渲染”，并修正 MTEXT 多行文字被折叠成一行的问题。用户在 Quick Look 里放大 DWG 时文字应保持矢量清晰；竖排（每行一个字）的 MTEXT 应保持逐行排列，而不是并成一行“拼 版 方 向”。

## Background

- 之前 CAD 预览把整张图编译为 SVG，再光栅化为 2048 长边位图，作为普通图片缩放。放大后位图被拉伸，字符发虚。
- `parse_mtext(...).to_plain_text()` 会把换行折成空格（`collapse`），MTEXT 的 `\P` 分段与 `rectangle_width` 自动换行全部丢失；竖排文本因此变成横向一行。
- acadrust 0.6.9 的 `explode_mtext` 已实现分段、按宽度换行、5/3 行距、附着点对齐与旋转（含 dwg 的 `x_direction`），可直接复用。

## Requirements

- R1. core：`E::MText` 不再手工 `parse_mtext` + 单条 `label`，改为 `EntityType::MText(..).explode()`，对返回的每个 `Text` 递归走现有 `entity()`；空结果计入 `skipped`。删除 `parse_mtext` 依赖。
- R2. app：CAD 图片仍以 `CAD_IMAGE_SIDE`（2048）作为整图与“实际大小”的基准；`PreviewData::Image` / `PreviewBody::Image` 额外携带 `Option<Arc<Drawing>>`，供 Quick Look 深度缩放时重渲染。
- R3. app：新增按窗口重渲染 —— 根 SVG 用 `viewBox` 截取位图坐标中的窗口，`width/height = 窗口像素 × density`，与整图共用同一 writer 与像素坐标系；`density` 取当前缩放，受 `CAD_WINDOW_SIDE`（8192）与 `CAD_WINDOW_PIXELS`（24M）封顶。
- R4. Quick Look：缩放 > 1.1 时按 pan/scale/viewport 计算可见位图矩形，四周留 25% 余量并钳在位图内；命中已有窗口（10% 容差/覆盖检查）则复用，否则后台渲染并覆盖到整图上方。旋转 ≠ 0 时不做窗口渲染。
- R5. 只接受 generation 与 pending 匹配的渲染回复；换图/复位/缩小/旋转时清空窗口并丢弃迟到结果，旧图延迟释放。
- R6. 测试：
  - core：竖排 MTEXT（4 行、行距 `height*5/3`、extents 覆盖末行）保持 4 条 Text；90° 旋转文本保持 `u=(0,5), v=(-5,0)`。
  - app：窗口裁剪落在位图内；窗口密度不超预算；Quick Look 中打开 DXF → 实际大小 → 滚轮放大后出现窗口，且 `ql-cad-window` 与 `ql-image` 的 bounds 位置/尺寸误差 ≤1.5px。
- R7. 文档：更新 `cad-quicklook.md`（深度缩放步骤、窗口复用、测试）与 `cad-preview.md`（MTEXT explode 行为）；新增 patch changeset（英/繁中/简中）。
- R8. 质量门：`cargo fmt --check` 干净；相关测试通过；`cargo lint` 的基线告警（clippy 1.100 对既有 `extend`/`fake.rs`/`pdf_merge.rs`）不在本任务范围内。

## Acceptance Criteria

- [x] 竖排 MTEXT 在预览中逐行显示，行距与附着点符合 acadrust 的 explode 结果。
- [x] 旋转文本方向不变。
- [x] Quick Look 放大到 >110% 后出现按窗口重渲染的清晰图层，位置与整图对齐。
- [x] 缩小/复位/旋转/换图会清掉窗口，不残留旧图。
- [x] core/app 相关测试与既有 Quick Look 测试通过。
- [x] 规范与 changeset 更新。

## Non-Goals

- 侧栏预览的深度缩放（侧栏没有缩放交互）。
- 旋转状态下的窗口重渲染（继续用整图位图）。
- 布局空间、3D、编辑、外部参照。
