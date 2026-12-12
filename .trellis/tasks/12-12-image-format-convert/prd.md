# 图片右键菜单格式转换

## Goal

在 Arke 文件列表内右键图片文件时提供「格式转换」子菜单，把选中的图片转换（导出）为目标格式的新文件：支持 PNG / JPEG / WebP / BMP / TIFF 五种目标，单项与多选批量均可用，保留原图，新文件与源文件同目录。

## 用户已确认的决策

1. 任务流程：轻量 Trellis 任务（PRD-only），评审后直接实施。
2. 交互形式：右键子菜单直接列目标格式，点选即转换，不做参数对话框。
3. 适用范围：支持多选批量转换（多选图片逐个转换为同一目标格式）。

## Requirements

### 菜单入口

- R1. 选中**恰好一个可解码图片**文件时，右键菜单出现「格式转换 ›」子菜单；多选时若**所有选中项均为可解码图片**也出现。
- R2. 子菜单列出固定目标：PNG、JPEG、WebP、BMP、TIFF；目标格式与源格式相同的条目隐藏（单张：等于源格式的项隐藏；多选：所有选中项都已等于该格式时隐藏）。
- R3. 可解码图片 = `png/jpg/jpeg/jfif/gif/bmp/webp/tif/tiff`（与缩略图 `can_thumbnail` 能力一致）；SVG、HEIC/HEIF、AVIF、RAW、PSD 暂不参与转换。混合选择（含非图片或不可解码类型）不显示子菜单。
- R4. 菜单位置纳入现有右键菜单顺序/隐藏体系：新增 `order` key 与 `menu_order::DEFAULT`、`workspace_menuprefs::MENU_PREFS` 同步登记，Settings › 右键菜单可排序/隐藏；图标复用现有图片类图标。
- R5. 菜单/提示文案全部走 `t!` key，7 个语言文件补齐；访问键按现有 access-key 规范补齐 `menu.*` + `access.*`。

### 转换执行

- R6. 点击某个目标格式后，在后台执行转换，UI 不卡顿；进度/结果接入操作中心（Op Center），沿用现有后台任务/`AppEvent` 模式。
- R7. 输出文件：与源文件同目录，命名为 `原文件名.<目标扩展名>`，重名时自动编号（复用 `path::unique_file_name`）；**不覆盖、不删除原图**。
- R8. 解码时应用 EXIF 方向（复用现有 `decode_photo` 的语义），导出像素方向与预览一致；GIF 动图只转换首帧（输出为静态图，后续可扩展）。
- R9. 编码参数：JPEG 质量 90（透明区域铺白）、WebP 无损、PNG 无损、BMP/TIFF 直出；目标 `jpeg` 的扩展名用 `.jpg`。
- R10. 多选批量：逐张转换，源格式已等于目标的文件跳过；全部被跳过时给出提示，不产生新文件。单张失败不影响其余文件继续，结束汇总成功/失败数量并给出可读错误。
- R11. 写入采用临时文件 + 重命名，任何失败不得留下半成品；并发/重名安全。
- R12. 完成后刷新列表（新文件可见），操作中心/提示显示成功数量与产物名（多选时给首张名称与总数）。

### 质量与测试

- R13. core 层新增转换模块（新文件读入 → 解码 → 目标编码），补单元测试：各目标格式往返（转出后用 `image` 解码校验尺寸/格式）、重名唯一化、跳过同格式、失败安全（损坏输入返回错误且无残留临时文件）。
- R14. app 层 GPUI 测试：菜单可见性（单选图片出现、混合选择不出现、目标等于源格式时对应项隐藏）、运行命令后产物落盘（参照 `tests_merge_pdf.rs` 模式，用真实小图夹具）。
- R15. 源码禁止裸 CJK 字符串（用 `\u{}` 转义）；颜色只用主题令牌；`ui_text_comes_from_locales` 等守卫测试通过。
- R16. 现有测试与 clippy 基线不回归（测试 `--test-threads=1`）。

## Non-Goals（本期不做）

- 参数对话框 / 质量选择 / 尺寸缩放 / 输出目录选择。
- 动图多帧保留（APNG/动态 WebP/GIF 动图）。
- SVG、HEIC/HEIF、AVIF、RAW、PSD 的转换（解码器不在 Rust 侧）。
- Windows 资源管理器 Shell 扩展注册。

## Acceptance Criteria

- [x] AC1 单选 jpg 等可解码图片右键出现「格式转换」子菜单；混合选择/非图片不出现；目标为源格式的条目被隐藏（R1–R3）。
- [x] AC2 点击目标格式后后台转换完成，同目录出现新格式文件，原图保留，重名自动编号（R6、R7）。
- [x] AC3 多选 N 张批量转换后生成 N 个新文件（已同格式的被跳过），提示汇总成功/失败数量（R10）。
- [x] AC4 损坏图片给出可读错误且目录无残留临时文件；JPEG 透明区域铺白不报错（R9、R11）。
- [x] AC5 新文件可被系统图片查看器/`image` 解码打开，尺寸与 EXIF 方向正确（R8、R13）。
- [x] AC6 菜单可被 Settings 隐藏/排序（prefs 表与 DEFAULT 一致），7 语言 key 齐全，守卫测试与既有基线不回归（R4、R5、R15、R16）。
- [x] AC7 新增 core/app 测试覆盖 R13/R14 场景并通过（R13、R14）。

## Verification（2026-12-12）

- 新增 core 11 测试、app 8 测试全绿；access_tests 16、menu_customize 5、merge_pdf 8、compress 31、compress_excel 12、extract_queue 4、views 62、popup_menus 29、lazy_submenus 6、menu_parts 21、remote 28、ops_panel 3 全绿。
- 全量：core 629 过 / 3 失败（2 项单跑通过，`net::unreachable_hosts…` 为 DNS 环境基线）；app 2024 过 / 11 失败（9 项单跑通过，中文排序 collation 与 DNS 为既有环境基线）；ignored 10 / 48。
- `cargo fmt --all -- --check` 干净；clippy 本次文件无告警（`-D warnings` 仅剩既有 `fake.rs`/`pdf_merge.rs` 基线）。
- 顺带修复既有 `ui_text_comes_from_locales` 违规：`tests_quick_look_text.rs` 两处裸中文改为 `\u{}` 转义（81146fc 起的基线失败，现守卫全绿）。

## Notes

- 解码/编码复用：`crates/core/src/thumbs.rs::decode_photo`（含 EXIF 方向、DCT 缩放能力）与 `crates/core/src/excel_compress.rs` 中的编码模板（JPEG 白底、PNG best 压缩）。
- `image` 0.25 工作区特性已包含 png/jpeg/gif/bmp/webp/tiff 编码器，WebP 仅无损编码（VP8L）。
- 菜单命令接入参考：`MenuCommand::MergePdf`（菜单 → 事件/任务 → `AppEvent` → 完成处理 + 刷新），批量子菜单可参考 `view_submenu` 构造。
