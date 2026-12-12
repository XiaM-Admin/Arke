# 图片右键菜单：转 ICO 图标

## Goal

在已上线的「格式转换」子菜单中新增目标格式 ICO：把选中的图片导出为 `.ico` 图标文件（单帧、PNG 压缩、最大 256×256、透明方形底）。单向：ICO 不作为转换源。

## 用户已确认的决策

1. 范围：只加“图片 → ICO”；`.ico` 文件仍不可作为转换源（`CONVERTIBLE_EXTENSIONS`/`can_convert_name` 不变）。
2. 任务流程：轻量 Trellis 任务（PRD-only），评审后直接实施。

## Requirements

- R1. 「格式转换」子菜单新增 ICO 行（位于 TIFF 之后）；对所有可转换源都显示；`.ico` 源不提供转换菜单（源列表不放宽）。当源本身是 ico 时该目标隐藏（`matches_extension("ico")`，防御性保留）。
- R2. 输出命名与现有格式一致：同目录 `stem.ico`，按列表与队列 claims 唯一化；原图保留；`.partial` 写入后改名，失败无残留。
- R3. 尺寸策略：不放大；任一边 >256 时按比例缩到最长边 256（高质量缩放）；随后居中铺到透明方形画布（边长 = 缩放后最长边，≤256、≥1）。非方形图片得方形图标，透明补边。
- R4. 编码：单帧 RGBA（保留透明，不铺白），PNG 压缩（`IcoFrame::as_png` 语义，`image` 的 `IcoEncoder`）；不加多尺寸帧（16/32/48/256）。
- R5. 依赖：工作区 `image` 依赖启用 `ico` feature（编码器随之引入解码器，但源列表仍不含 ico）。
- R6. 文案：新增 `menu.convert_ico` 与 `access.convert_ico`（7 语言）；子菜单访问键在 `convert_sub` 测试行中唯一；`LABELS` 登记。
- R7. 测试：
  - core：PNG→ICO 输出可被 `image` 读回（格式为 Ico、方形尺寸、透明补边、颜色近似）；大于 256 的源缩到 256×256；扩展名族匹配与源列表负例（`a.ico` 不可作源）。
  - app：单选 PNG 的子菜单包含 ICO；运行命令后磁盘出现 `.ico` 且可解码；既有子菜单断言更新。
- R8. 质量：无裸 CJK 字面量；颜色只用主题令牌（本功能不涉及 UI 颜色）；`cargo fmt` 干净、本次文件 clippy 无告警、既有测试基线不回归。
- R9. 变更记录：更新已存在的 changeset（未发布前不新增第二条），说明目标格式包含 ICO。

## Non-Goals（本期不做）

- 多尺寸图标容器（一次写入 16/32/48/256 多帧）。
- ICO → 其它格式（ICO 作为源）。
- CUR 光标文件、PNG 之外的内嵌编码选择。

## Acceptance Criteria

- [x] AC1 图片右键「格式转换」出现 ICO 目标；`tests_convert_image` 子菜单断言更新且通过（R1、R6、R7）。
- [x] AC2 PNG→ICO 后磁盘出现唯一命名的 `.ico`，可被 `image` 解码，方形透明补边，原图保留（R2–R4、R7）。
- [x] AC3 400×200 等大图转出 256×256（等比+透明补边），未被放大或变形（R3、R7）。
- [x] AC4 7 语言 key 齐全、访问键测试通过；fmt/clippy 与既有基线不回归（R6、R8）。
- [x] AC5 changeset 文案含 ICO（R9）。

## Verification（2026-12-12）

- core：13 项 image_convert 测试全绿（新增 `an_icon_is_a_transparent_square`、`a_large_image_shrinks_to_the_icon_limit`）。
- app：9 项 convert_image 测试全绿（新增 `a_png_converts_to_an_icon`）；access_tests 16、ui_text_comes_from_locales 通过。
- 全量：core 631 过 / 3 失败、app 2025 过 / 11 失败，失败名单与上轮环境基线逐名一致（单跑 9 项通过；中文排序 collation、DNS 为既有环境基线）；ignored 10 / 48。
- `cargo fmt --all -- --check` 干净；本次文件 clippy 无告警。
- changeset 已更新（三种语言均含 ICO）。
