# arke-core 接入与本地化约定（研究报告）

## 结论

移植 ExcelCompressor 的 `xlsx_zip.rs` + `image_compress.rs` 到 arke-core **可行且不需要新依赖**：
- `zip`（`Cargo.toml:53`，lock 9.6.1，声明 "9"）、`quick-xml 0.42`（`:66`）、`image 0.25`（`:75`，features 含 png/jpeg/gif/bmp/webp/tiff）已在 core 直接依赖（`crates/core/Cargo.toml:23,25,26`）。
- 引擎两个文件不使用 rayon（rayon 仅在不移植的 `compressor.rs`）；core 不直接依赖 rayon，不要引入。
- zip 9.6.1 与源项目 9.8.2 的 writer API（SimpleFileOptions/start_file/add_directory/finish/compression_level）经源码核对一致；Arke feature `deflate` 是源 `deflate-flate2-zlib-rs` 超集。
- quick-xml 版本完全一致（0.42.0），Writer 默认 feature 即有。

## core API 风格（新模块必须遵守）

- 模块声明：`crates/core/src/lib.rs:94-148` 扁平 `pub mod`；新模块在此加一行；`//!` 说明动机；平台无关无 GPUI。
- 错误：thiserror typed enum，Display 用 `t!("excel.*")`，底层挂 `#[source]`（参照 `archive.rs:40-44 ArchiveError`、`pdf_merge.rs:78-104 MergeError`）。**禁止新代码 `Result<T,String>`**（spec arke-app/backend/error-handling.md:15）。
- 进度/取消形状（参照 `archive.rs:425-446`、`pdf_merge.rs:106-126`）：
  ```rust
  pub struct ExcelCompressOptions<'a> {
      pub cancel: &'a AtomicBool,
      pub progress: &'a (dyn Fn(ExcelCompressProgress) + Sync),
      // ...压缩参数
  }
  pub fn compress(input: &Path, output: &Path, opts: &ExcelCompressOptions<'_>)
      -> Result<ExcelCompressSummary, ExcelCompressError>;
  ```
- 取消在循环间检查，结果 Summary 带 `cancelled: bool`；写 `dest.partial` 成功后 rename、失败删除（`archive.rs:515-524`）；入口 `crate::fs::debug_assert_not_ui_thread(...)`（`archive.rs:447`）。
- 公开 API 必须 typed Result；测试全为内联 `#[cfg(test)] mod tests`（core 无 tests/ 目录）；dev-deps 已有 `tempfile`。

## 与 office.rs 的关系

`office.rs` 是预览专用：`Package` 私有（`:109-111`）、`MAX_FILE=50MiB`/`MAX_PART=4MiB` 截断（`:19-33`）、`read_workbook` 输出已格式化的可见表网格（`:1339-1451`），**不能复用**。可借鉴的是 OLE 魔数常量（`office.rs:51`）与 Xml 解析包装；或在新模块复制 8 字节判断。注意 `office_kind` 接受 xlsm/xltx（`:70`），菜单条件请按扩展名精确判断 `.xlsx`。

## 夹具与测试

- `crates/core/src/office.rs:1891-2020` `#[cfg(any(test, feature="test-support"))] pub mod fixtures`：
  - `package(parts: &[(&str,&[u8])]) -> Vec<u8>`（zip 内存包，`:1909-1913`）；
  - `xlsx(sheets, shared, styles) -> Vec<u8>`（最小 xlsx，`:1985-2020`）。不含 media/[Content_Types].xml，图片用例需用 `package()` 自拼 part 或扩展夹具。
- app dev-deps 已开 `arke-core/test-support`（`crates/app/Cargo.toml:146`）。
- 跑法：core `cargo nextest run -p arke-core`；app `cargo test -p arke-app --bin arke -- --test-threads=1 <filter>`（app 无 lib）；CI 用 nextest。

## 本地化

- 三个 yml：`crates/core/locales/core.yml`（751 行）、`crates/app/locales/app.yml`（12541 行）、`crates/remote/locales/remote.yml`；每 key 并列 7 语言：en/zh-TW/zh-CN/de/es/pt-BR/ja。
- 新 key 落点：app.yml `menu.compress_excel`（参照 `:6905`）、`menupref.compress_excel`（`:6913`）、`access.compress_excel`（参照 access.* `:11130`）、`op.compress_excel`（`:6977`）、面板与结果一组（参照 batch_rename 组 `:11854`）；core.yml `excel.*` 错误（参照 archive.* `:442`）。
- 守卫测试 `crates/app/src/tests.rs:6794-6916 ui_text_comes_from_locales`：扫描 `crates/app/src` 与 `crates/core/src` 字符串字面量（跳过 `tests.rs`，遇 `#[cfg(test)] mod tests` 截断；注释跳过），CJK 直接用 `\u{...}` 转义；`op./menu./access.` 前缀字面量即使不在 `t!()` 也算 key，7 语言必须齐全。

## 图标 / 菜单登记成本

- `Icon` 宏表：`crates/app/src/assets.rs:19-196`（`Zip => "zip"` :150、`MergePdf` :151、`FtSheet` :93）；SVG 在 `crates/app/assets/icons/`。**复用 `Icon::Zip` 零成本**。
- Op Center 动词图标：`crates/app/src/op_center.rs:391-399 op_icon(verb)`，未知默认 Copy，可加 `op.compress_excel => Icon::Zip`。
- 菜单顺序：`crates/app/src/menu_order.rs` DEFAULT 表（22 项，`Ranks([u8; DEFAULT.len()])` 自动适配）；`workspace_menuprefs.rs` MENU_PREFS 两表一致由测试 `every_entry_has_its_row`（:1001）强制。
- 菜单测试数据表需同步：`explorer_menu.rs:5204/5222/5293/5353/5391`（LOCALES/MENUS/LABELS/访问键唯一性/字母在标签内）。

## 风险与改造点清单

1. 引擎 `Result<_,String>` + 中文进度串 → typed error + `t!("excel.*")` / 结构化进度。
2. 无取消点 → sheet/图片循环插 `cancel.load(Relaxed)`，取消删工作文件。
3. core 约定不覆盖 dest：core 只写调用方给的 work 路径；`.bak`、rename、负优化回退由 app 完成。
4. 整包读入内存（`HashMap<String,Vec<u8>>`）→ 加文件大小上限或日志，防超大文件 OOM。
5. 菜单/Op 接线：`MenuCommand::CompressExcel` → `glyph_for` → 菜单构建（单选且 .xlsx）→ 分发 → OpCenter::begin + spawn_thread + Done 事件刷新。
6. `menu_order` + `workspace_menuprefs` 登记；`access.compress_excel`；测试数据表同步。
