# ExcelCompressor 引擎移植要点（源码研究）

来源项目：`C:\Users\14244\source\repos\项目归档\excel_compressor`（Rust 重写版 v1.1.0，无 git 仓库）。
目标：把 ZIP/XML 层压缩引擎移植进 `arke-core`，去掉其 CLI/GUI/Win32 依赖。

## 模块清单与取舍

| 源文件 | 内容 | 移植取舍 |
|---|---|---|
| `src/xlsx_zip.rs`（~1360 行） | 核心 xlsx 压缩 | **整体移植** |
| `src/image_compress.rs`（~285 行） | 内嵌图片重压缩 + XML 引用改写 | **整体移植** |
| `src/utils.rs` 中 `try_parse_numeric` / `format_size` / 单元格引用工具 | 类型优化与坐标解析 | 按需移植（`format_size` 用 core 现有等价物） |
| `src/compressor.rs` | 编排：临时文件、负优化保护、.bak 流程 | 只移植语义（负优化 + .bak + 临时文件），编排由 Arke app 层已有任务框架承担 |
| `src/analyzer.rs` / `src/config.rs` / `src/gui.rs` / `src/main.rs` / `src/xls_conv.rs` | 诊断/配置/Win32 GUI/CLI/xls 转换 | **不移植**（本期非目标） |

依赖核对：`quick-xml 0.42`、`zip 9.8`（deflate-flate2-zlib-rs）、`image 0.25`（features: rayon/jpeg/png/bmp/gif/tiff/webp）、`rayon 1.12` —— 与 Arke 工作区已有版本/特性一致，无需引入新依赖。

## 核心 API（源签名）

```rust
// xlsx_zip.rs
pub struct XlsxCompressStats {
    pub processed_sheets: usize,
    pub removed_hidden_sheets: usize,
    pub removed_rows: usize,
    pub removed_cols: usize,
    pub optimized_cells: usize,
    pub compressed_images: usize,
    pub image_saved_bytes: u64,
    pub removed_shared_strings: usize,
    pub removed_orphan_media: usize,
}

pub fn compress_xlsx_to_xlsx(
    input_path: &Path,
    output_path: &Path,
    trim_mode: TrimMode,        // TailOnly | AllEmpty | None
    optimize_types: bool,
    compress_pics: bool,
    max_img_width: u32,
    jpeg_quality: u8,
    png_to_jpeg: bool,
    keep_hidden: bool,
    progress: &mut dyn FnMut(&str, u8),
) -> Result<XlsxCompressStats, String>;

// image_compress.rs
pub fn compress_media_entries(
    entries: &mut HashMap<String, Vec<u8>>,  // zip 路径 -> 字节（整包读入内存）
    max_width: u32, jpeg_quality: u8, png_to_jpeg: bool,
) -> MediaCompressStats;
pub fn remove_orphan_media(entries: &mut HashMap<String, Vec<u8>>) -> usize;
```

内部关键函数（均在 `xlsx_zip.rs`）：
- `parse_workbook_rels` / `parse_workbook_sheets`：解析 `xl/workbook.xml` 与 `xl/_rels/workbook.xml.rels`，得到 `SheetMeta { name, r_id, state, target_zip_path }`。
- `remove_hidden_sheets_from_workbook` + `remove_rels_by_ids` + `remove_content_type_overrides`：移除隐藏表的完整链（workbook.xml、rels、[Content_Types].xml、sheets 实体与 sheet rels）。
- `parse_shared_strings` / `prune_shared_strings_xml` / `remap_sheet_shared_string_indices`：统计引用后重建 sharedStrings 并重映射各 sheet 的 `t="s"` 索引。
- `process_worksheet_xml`：流式（quick-xml）处理工作表——空行空列裁剪、行列坐标重写（`rewrite_row_start`/`rewrite_cell_ref`）、合并单元格范围重映射（`remap_merge_ref`）、类型优化（`inspect_and_optimize_cell_subtree`）。
- `rewrite_col_element`：列宽等 `<col>` 定义随列删除重映射。

## 关键算法与不变量（移植时不可丢）

1. **类型优化安全规则**（`utils.rs::try_parse_numeric`）：
   - 前导零保护：`"00123"`、`"050000"`、`"00.5"` 不转数值。
   - 有效数字 >15 位不转（身份证/长订单号防精度丢失）。
   - 只接受纯 ASCII 数字/负号/小数点，其他一律保持文本。
2. **隐藏表移除**：仅当至少保留 1 个可见表时才移除；`veryHidden` 与 `hidden` 同处理；同时清理该表的 `xl/worksheets/_rels/*.rels` 及 [Content_Types].xml 中的 Override。
3. **额外清理**：`docProps/thumbnail.*` 与 `xl/calcChain.xml`（含 workbook.xml.rels 中关系）直接移除。
4. **sharedStrings**：先扫描全部 worksheet 的引用计数，重建 `sharedStrings.xml` 并把各 sheet 的 `t="s"` 值改为新索引；无引用条目删除。
5. **图片**：
   - 支持 png/jpg/jpeg/bmp/gif/tiff/webp；超宽按 Lanczos3 等比缩放。
   - PNG/BMP/WEBP 在 `png_to_jpeg` 且**无透明像素**时转 JPEG（RGBA 先按白底 flatten）；GIF 统一转 PNG。
   - 重编码后 ≥ 原大小则保留原图（转换场景回退跳过；同名重编码计为已压缩但不写更差内容——注意源实现此分支有重复计数瑕疵，移植时修正：`new_key == key && new_size >= original_size` 应 `.continue` 不计数）。
   - 改名（如 `image1.png` → `image1.jpg`）必须改写所有 `.rels`/`.xml` 中引用与 `[Content_Types].xml` 的 `Extension`/`ContentType`。
6. **孤立媒体清理**：媒体文件名未出现在任何 `.rels`/`.xml`（除 `[Content_Types].xml`）文本中即删除。文本 contains 匹配较粗糙但可用；移植可保留（注意先于图片压缩执行）。
7. **加密文件检测**：zip 打开失败时读前 8 字节，OLE2 CFB 魔数 `D0 CF 11 E0 A1 B1 1A E1` → 返回「已加密，请先解除密码」。
8. **负优化保护与 .bak（源 `compressor.rs` 语义，app 层实现）**：
   - 同路径/需回退时写入临时工作文件 `.{原名}.{pid}.{tid}.work{ext}`。
   - `keep_if_larger && 同格式 && 新大小 >= 原大小`：删除工作文件、保留原文件、不生成 .bak，报告「已保留原文件」。
   - 原地覆盖：先删旧 `.bak`，`rename(原文件 -> .bak)`，再 `rename(工作文件 -> 原文件)`；第二步失败则回滚 `.bak`。
9. **Zip 重写**：保留原条目顺序（`entry_order`），未修改条目沿原压缩方式；写回时统一 Deflate（`SimpleFileOptions`），mimetype 顺序非 xlsx 必需。

## 已知瑕疵（移植时修正）

- 图片压缩统计在「重编码未变小且同名」分支会计数但未节省，需改为跳过。
- 「移除孤立媒体」用文件名子串匹配，存在极小误删风险；可接受，但注释说明。
- 源 CLI 中 `--keep-if-larger` 等若干变量预留未用；移植时不要带上。

## 与 Arke 的接入假设（待设计确认）

- 引擎 → `arke-core` 新模块（建议 `excel/compress.rs` 或单文件 `excel_compress.rs`），API 暴露 `compress_xlsx(input, output, options, progress)` + `ExcelCompressOptions { preset 展开后的字段 }` + stats。
- 临时文件/.bak/原子替换由 app 层任务调用 core 完成，以复用 Arke 的操作中心进度与错误提示。
- 取消：源引擎无取消点；若 op center 要求，可在 sheet/图片循环处插入 `is_cancelled()` 回调，取消时删除工作文件。
