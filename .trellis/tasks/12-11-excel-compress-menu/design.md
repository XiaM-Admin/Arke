# 设计：右键 Excel 文件压缩功能

对应 PRD：`.trellis/tasks/12-11-excel-compress-menu/prd.md`（R1–R20）。
研究依据：`research/excel-compressor-source.md`、`research/arke-core-integration.md`、`research/arke-app-wiring.md`。

## 1. 决策总览

| 决策点 | 选择 | 理由 |
|---|---|---|
| 入口 | Arke 内右键菜单，仅单选 `.xlsx` | 用户确认；不做 Shell 扩展 |
| 交互 | 先弹选项面板（档位 + 参数），确认后执行 | 用户确认 |
| 输出 | 原地覆盖 + `.bak`（重名自动编号） | 用户确认；备份用 `path::unique_file_name` 防覆盖旧备份 |
| 引擎 | 移植 ExcelCompressor 的 `xlsx_zip.rs` + `image_compress.rs` 到 `arke-core` | 依赖版本一致，零新增依赖 |
| 面板模式 | Workspace 持有的模态 Entity（仿 `batch_rename.rs`） | 符合 `.trellis/spec/arke-app/backend/modal-dialogs.md` |
| 后台任务 | 复用归档队列（`ExtractJob` / `queue_archive_job` / OpCenter） | 与 Compress/MergePdf 同构，进度/取消/队列免费获得 |
| 图标 | 复用 `Icon::Zip` | 零成本，语义相符 |

## 2. 架构与数据流

```
右键 .xlsx（单选）
  explorer_menu::build_menu → MenuCommand::CompressExcel
  点击 → ExplorerEvent::CompressExcel { path }
    Workspace::on_explorer_event → open_compress_excel(source, path)
      CompressExcelDialog（模态）→ CompressExcelEvent::Submit(ExcelChoice)
        Explorer::start_compress_excel(path, choice)
          OpCenter::begin("op.compress_excel")
          queue_archive_job(kind=CompressExcel) → spawn_thread
            arke_core::excel_compress::compress_in_place(path, &ExcelOptions)
              （写 work 文件 → 负优化判断 → .bak → 原子替换）
          AppEvent::CompressExcelDone { job, result, name }
            handle_compress_excel_done → OpCenter::finish + notice + refresh 列表
```

两层职责：
- **core**：纯文件操作引擎（读 xlsx、改 XML/图片、写 work、备份与原子替换、负优化保护）。无 GPUI、无 `t!` 之外的 UI 依赖。
- **app**：菜单可见性、模态面板、后台线程/队列/进度/取消、结果提示与列表刷新、本地化。

## 3. core 设计：`crates/core/src/excel_compress.rs`

### 3.1 文件与模块

- 新文件 `crates/core/src/excel_compress.rs`（单文件，参照 `office.rs` 一个格式一个模块；移植内容分节：公共 API、ZIP 读取、隐藏表、sharedStrings、worksheet 处理、图片、ZIP 写回、测试）。
- `lib.rs` 模块表按字母序插 `pub mod excel_compress;`（约 `:94-148`，`entry` 与 `exif` 之间）。
- 复用：`crate::format::format_size`、`crate::path::unique_file_name`、`crate::fs::debug_assert_not_ui_thread`；`quick_xml`、`zip`、`image` 均为现有依赖，不新增。

### 3.2 公共 API

```rust
pub const MAX_XLSX_BYTES: u64 = 512 * 1024 * 1024; // 整包读入内存，防 OOM

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcelTrim { None, TailOnly, AllEmpty }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExcelImageOptions {
    pub max_width: u32,     // 调用方已保证 100..=4096
    pub jpeg_quality: u8,   // 10..=100
    pub png_to_jpeg: bool,
}

pub struct ExcelOptions<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(ExcelProgress) + Sync),
    pub trim: ExcelTrim,
    pub optimize_types: bool,
    pub keep_hidden: bool,
    pub image: Option<ExcelImageOptions>, // None = 不压图片
}

/// 字节口径，与 archive::ExtractProgress 同义，便于 app 原样转发。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExcelProgress { pub done: u64, pub total: u64, pub files: u64 }

pub struct ExcelCompressStats {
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

pub struct ExcelCompressSummary {
    pub stats: ExcelCompressStats,
    pub before: u64,
    pub after: u64,            // 实际保留文件的大小（保原件时 == before）
    pub backup: Option<PathBuf>,
    pub kept_original: bool,
    pub cancelled: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ExcelCompressError {
    #[error("{}", t!("excel.not_xlsx", path = .path.display()))]
    NotXlsx { path: PathBuf },
    #[error("{}", t!("excel.too_large", size = .size))]
    TooLarge { size: String },
    #[error("{}", t!("excel.encrypted"))]
    Encrypted,
    #[error("{}", t!("excel.not_zip"))]
    NotZip,
    #[error("{}", t!("excel.read_failed", path = .path.display(), error = .source))]
    Read { path: PathBuf, #[source] source: std::io::Error },
    #[error("{}", t!("excel.write_failed", error = .source))]
    Write { #[source] source: std::io::Error },
    #[error("{}", t!("excel.xml_failed", error = .detail))]
    Xml { detail: String },
    #[error("{}", t!("excel.backup_failed", error = .source))]
    Backup { #[source] source: std::io::Error },
    #[error("{}", t!("excel.replace_failed", error = .source))]
    Replace { #[source] source: std::io::Error },
}

pub fn compress_in_place(path: &Path, opts: &ExcelOptions<'_>)
    -> Result<ExcelCompressSummary, ExcelCompressError>;
```

`Display` 全部走 `core.yml` 的 `excel.*`（7 语言）；不把 `zip`/`quick_xml` 错误类型泄漏进公开签名（内部映射为 `Xml`/`NotZip`）。

### 3.3 执行流程（`compress_in_place`）

1. `debug_assert_not_ui_thread("excel_compress", path)`。
2. 校验扩展名为 `xlsx`（忽略大小写，否则 `NotXlsx`）；`metadata().len() > MAX_XLSX_BYTES` → `TooLarge`。
3. 打开 ZIP；失败时读前 8 字节，OLE2 CFB 魔数 `D0 CF 11 E0 A1 B1 1A E1` → `Encrypted`，否则 `NotZip`。读取全部条目到 `HashMap<String, Vec<u8>>` 并记录 `entry_order`；声明解压总量 > 2 GiB → `TooLarge`。
4. 依次变换（全部移植自源项目）：
   1. 解析 `xl/workbook.xml` + rels → `SheetMeta`；`!keep_hidden` 且至少 1 个可见表时移除 hidden/veryHidden 表（workbook.xml、workbook.xml.rels、[Content_Types].xml、worksheets 实体与 sheet rels）。
   2. 移除 `docProps/thumbnail.*`、`xl/calcChain.xml` 及其 rels 关系、Content_Types Override。
   3. 图片（`opts.image`）：先清理孤立媒体；再逐张限宽 Lanczos3 缩放、JPEG/PNG 重编码、按需 PNG→JPEG（白底 flatten）、改名后改写所有 `.rels`/`.xml` 引用与 Content_Types。修正源项目「重编码未变小却计数」的统计瑕疵（`new_key == key && new_size >= original_size` → 跳过不计数）。
   4. 若 `image: None` 仍执行孤立媒体清理（与源项目一致）。
   5. sharedStrings：统计各表引用 → 清理未引用条目 → 重映射各 sheet `t="s"` 索引。
   6. 逐表 `process_worksheet_xml`：空行空列裁剪（TailOnly/AllEmpty）、行列坐标重写、`<col>` 定义重映射、合并单元格范围重映射、文本数字类型优化（前导零 / >15 位有效数字 / 非纯数字保护，源 `try_parse_numeric` 语义）。
5. 写出：在**同目录**创建唯一工作文件（`unique_file_name(stem, "xlsx.partial"?, …)` 或 `.arke-<pid>-<seq>.xlsx.partial`，见 3.5），`ZipWriter` 按 `entry_order` 重写（Deflated, level 9），新增条目排序追加。
6. 取消检查点：每个阶段前、每张工作表/图片处理间、写回前；命中则删除工作文件，返回 `Ok(Summary { cancelled: true, stats: 已处理部分, before, after: before, backup: None, kept_original: false })`。
7. 负优化：`candidate = metadata(work).len()`；`candidate >= before` → 删除工作文件，返回 `Ok(Summary { kept_original: true, after: before, backup: None, .. })`。
8. 备份与替换：
   - `backup = unique_file_name(原文件名, "bak", 目录内 exists)` → 重命名原文件 → backup；
   - `rename(work, path)`；失败则回滚 `backup → path` 并返回 `Replace`；
   - 成功后 `after = candidate`，`backup = Some(...)`。
9. 进度口径：`total` = 全部条目解压大小之和；`done` = 已处理/已写回字节；`files` = 已处理条目/工作表计数。进度只在阶段边界与条目间回调（不做逐字节回调）。

### 3.4 语义约束

- **不覆盖、不删除旧 `.bak`**：`unique_file_name` 生成 `名.xlsx.bak`、`名.xlsx (2).bak`……（PRD R9）。
- **失败安全**：工作文件在任何错误/取消路径删除；原文件仅在「备份成功」后才会被替换，替换失败回滚。唯一风险窗口是 `原文件→bak` 与 `work→原文件` 之间（进程崩溃），与源项目一致，接受。
- **不加锁**：并发由 app 层的同文件在途检查兜底（见 4.5）；即使绕过，工作文件唯一、最后完成者胜出，不会留下半成品。
- **类型优化只处理纯文本单元格**：`t="s"` 共享字符串按解析后的文本判定；含空格/换行/公式/富文本的运行块不处理（沿用源实现）。
- 源实现中 `#[allow]`/未用变量（`removed_names`）不移植；`process_worksheet_xml` 的 `Result<_, String>` 内部保留，公开边界一律 `ExcelCompressError`。

### 3.5 工作文件命名

- 同目录、不可见：`.<原文件名>.<pid>-<进程内序号>.xlsx.partial`（常量 `AtomicU64` 序号），创建失败重试一次；保证与源文件同卷以支持原子 `rename`。
- 不用 `tempfile`（非 core 直接依赖；同卷约束）。

### 3.6 core 测试（内联 `#[cfg(test)] mod tests`）

用 `office::fixtures::package/xlsx` + `tempfile::tempdir` 构造夹具：
1. 裁剪：含尾部空行空列 + 中部空列的 worksheet，`TailOnly` 只删尾部、`AllEmpty` 删全空；行列引用与 `<mergeCells>` 重映射后的 XML 可被 quick-xml 解析。
2. 类型优化：`00123`、18 位编号、`12.5`、`-7`、`1e3` 文本 → 仅 `12.5`/`-7` 变数值；统计数正确。
3. 隐藏表：`hidden`/`veryHidden` 在 `keep_hidden=false` 时从 workbook.xml/rels/Content_Types/实体四层消失；`keep_hidden=true` 原样保留；全隐藏工作簿不删。
4. sharedStrings：重复/未引用字符串被清理且各 sheet 索引重映射后文本不变。
5. 图片：自拼 `xl/media/image1.png`（用 `image` 编码 4×4 或 8×8 不透明 PNG）+ drawing rels；`image: Some` 后重编码更小、引用与 Content_Types 按扩展名改写；未变小则保留原图；不透明 PNG 在 `png_to_jpeg=true` 时变 `.jpg` 且 rels 同步。
6. 负优化：压缩后更大（构造噪声数据）→ `kept_original=true`、原字节不变、无 `.bak`、无 `.partial` 残留。
7. 成功路径：`backup` 存在且内容 == 原文件；原文件 == 压缩产物；已有 `.bak` 时生成 `(2).bak`。
8. 取消：进入处理前置 cancel → `cancelled=true`、无 `.partial`、原文件未动。
9. 加密：CFB 头字节 → `Encrypted`；损坏 zip → `NotZip`。
10. 大小上限：metadata 超限 → `TooLarge`（可用稀疏文件或直接构造参数单测判断函数）。

## 4. app 设计

### 4.1 菜单（`crates/app/src/explorer_menu.rs`）

- `MenuCommand::CompressExcel`（枚举 :98 区，`Compress`/`MergePdf` 旁）。
- `glyph_for`：`C::CompressExcel => Icon::Zip`。
- `build_menu` 文件分支（`:2150` 的 `!search_mode` 块内，紧跟 Compress 之后）：
  ```rust
  let xlsx = single
      && path.extension().and_then(OsStr::to_str).is_some_and(|e| e.eq_ignore_ascii_case("xlsx"));
  if xlsx {
      entries.push(item(lab("compress_excel", t!("menu.compress_excel")), None, C::CompressExcel));
  }
  ```
  仅单选、非目录、非搜索模式（与 Compress/MergePdf 一致）。
- `run_menu_command`：`C::CompressExcel => { if let Some((path, false)) = targets.first() { cx.emit(ExplorerEvent::CompressExcel { path: path.clone() }); } }`（菜单已 take；面板由 Workspace 开）。
- 偏好与顺序：
  - `pref_key`：`C::CompressExcel => Some("compress_excel")`；
  - `local_only`：加 `C::CompressExcel`（服务器路径不显示）；
  - `menu_order::DEFAULT` → `[&str; 23]`，在 `"archive"` 后加 `"compress_excel"`；
  - `workspace_menuprefs::MENU_PREFS` 在 `archive` 后加行：`key "compress_excel"`、`icon Icon::Zip`、`label "menupref.compress_excel"`、`note Some("menupref.compress_excel_note")`、`switch_id Some("menu-pref-compress_excel")`（`every_entry_has_its_row` 强制两表一致）。
- 访问键测试表：`access_tests::MENUS` 加 `file_xlsx` 行（`open compress compress_excel move_new choose_app shelf copy_path reveal props more cut copy rename delete copy_rel link keep free`，与同一菜单集合保持一致），`LABELS` 加 `compress_excel=menu.compress_excel`。`access.compress_excel` 字母需在同菜单内唯一且（西文）出现在标签中，按测试失败调整。

### 4.2 事件

- `ExplorerEvent::CompressExcel { path: PathBuf }`（`explorer.rs:524` 区，`BatchRename` 旁）。
- `AppEvent::CompressExcelDone { job: u64, result: Result<ExcelCompressSummary, ExcelCompressError>, name: String }`（`explorer.rs:344` 区，`CompressDone` 旁）；`handle_event` 分发到 `handle_compress_excel_done`。

### 4.3 选项面板 `crates/app/src/compress_excel.rs`（仿 `batch_rename.rs`）

- `main.rs` 加 `mod compress_excel;`。
- 数据类型（app 侧，档位是 UI 概念）：
  ```rust
  pub(crate) enum ExcelTier { Lossless, Balanced, Extreme }
  #[derive(Clone)]
  pub(crate) struct ExcelChoice {
      pub trim: ExcelTrim,
      pub optimize_types: bool,
      pub keep_hidden: bool,
      pub image: Option<ExcelImageOptions>,
  }
  impl ExcelTier {
      fn choice(self, width: u32, quality: u8, png_to_jpeg: bool, keep_hidden: bool) -> ExcelChoice;
  }
  ```
  档位展开：
  - Lossless：`trim=TailOnly, optimize=false, image=None`
  - Balanced：`trim=TailOnly, optimize=true, image=Some(800/85/png_to_jpeg=false)`
  - Extreme：`trim=AllEmpty, optimize=true, image=Some(640/72/true)`
  - 手动改动任一参数 → 显示「自定义」，保留当前展开值；宽度选项 `[640,800,1200,1920]`，质量选项 `[72,85,92]`。
- 事件：`CompressExcelEvent::{ Submit(ExcelChoice), Closed }`。
- 结构：`CompressExcelDialog { name, tier: Option<ExcelTier> /*None=自定义*/, width, quality, png_to_jpeg, keep_hidden, focus, closed }`。
  - `new(name, window, cx)`：默认 Balanced、800、85、png=false、keep_hidden=true；`window.focus` 到首个 chip。
  - `submit()`：`cx.emit(Submit(choice))`（无异步提交，无需 `submitting` 门控；Esc/veil 仅在已关闭前有效）。
- `Render`：照抄 batch_rename 的 `veil` + `panel` 结构（`Role::Dialog`、Esc 关闭、`stop_propagation`、`theme::overlay()/elev_3()`），内容：
  1. 标题 `excel.title` + 文件名（小号灰字）。
  2. 档位行：三个 chip（`excel.tier_lossless/balanced/extreme`）+ 自定义时额外显示 `excel.tier_custom` 状态 chip（选中态跟随 `tier`）。
  3. 图片区：`excel.max_width` 四个 chip、`excel.quality` 三个 chip、`excel.png_to_jpeg` 开关；`image.is_none()`（无损）时整区禁用。
  4. `excel.keep_hidden` 开关（始终可用，默认开）。
  5. 页脚：`excel.close`（取消）+ 主按钮 `excel.start`。
  - 只用主题令牌（`theme::*`、`a11y_switch` 等），无硬编码颜色。
- 测试钩子：`#[cfg(test)] pub(crate) fn set_tier/set_width/set_quality/toggle_png/toggle_keep_hidden/submit_for_test`，以及读状态 `choice_for_test()`。

### 4.4 Workspace 持有

- `workspace.rs`：`struct CompressExcelSlot { dialog: Entity<CompressExcelDialog>, _events: Subscription, _source: Subscription }`；字段 `compress_excel: Option<CompressExcelSlot>`（初始化 `None`）。
- `on_explorer_event`：`ExplorerEvent::CompressExcel { path } => self.open_compress_excel(source, path.clone(), window, cx)`。
- `open_compress_excel`（照抄 `open_batch_rename` :1705-1759）：`is_some()` 早退（单例）→ `cx.new` → `cx.observe_release(source, |this,…| this.compress_excel = None)` → `cx.subscribe_in(&dialog, window, …)`：
  - `Submit(choice)`：若源 Explorer 仍存活 → `source.update(cx, |e, cx| e.start_compress_excel(path.clone(), choice, cx))`；随后清空 slot。
  - `Closed`：清空 slot。
- 渲染：Workspace 根 `children`（:3743-3762 区）加 `.children(self.compress_excel.as_ref().map(|s| s.dialog.clone()))`。
- 测试钩子：`#[cfg(test)] pub(crate) fn compress_excel_for_test(&self)`。

### 4.5 后台任务（`explorer_menu.rs`）

- `ArchiveKind::CompressExcel` + `verb() -> "op.compress_excel"`。
- `ExtractJob` 增加字段 `source: Option<PathBuf>`（原地任务的目标文件；现有 Extract/Compress/MergePdf 构造处填 `None`），用于同文件在途去重。
- `fn start_compress_excel(&mut self, path: PathBuf, choice: ExcelChoice, cx: &mut Context<Self>)`：
  1. `name = file_name`；
  2. 若 `self.extract_jobs` 中已有 `kind == CompressExcel && source == Some(path)` → `self.notice = Some(t!("excel.busy", name = name))`，返回；
  3. `OpCenter::begin(cx, "op.compress_excel", Some((name.clone(), 1)))`；
  4. `queue_archive_job(ExtractJob { name, archive: None, kind: CompressExcel, job, ops, progress: default, claim: None, source: Some(path.clone()) }, "compress-excel", move |_shell, progress, ops| { … }, cx)`；
  5. 线程内：
     ```rust
     let core_progress = |p: ExcelProgress| progress(ExtractProgress {
         done: p.done, total: p.total, files: p.files,
     });
     let result = arke_core::excel_compress::compress_in_place(&path, &ExcelOptions {
         cancel: &ops.cancel, progress: &core_progress,
         trim: choice.trim, optimize_types: choice.optimize_types,
         keep_hidden: choice.keep_hidden, image: choice.image,
     });
     AppEvent::CompressExcelDone { job, result, name }
     ```
- `handle_compress_excel_done(id, result, name, cx)`（仿 `handle_merge_done`）：
  - `take_extract_job(id)`；`OpCenter::finish(cx, job, "op.compress_excel", &outcome(result.as_ref().map(|s| s.cancelled)))`；
  - `Err(e)` → `self.error = Some(t!("excel.failed", name = name, error = e))`；
  - `Ok(s) if s.cancelled` → `self.notice = Some(t!("excel.cancelled"))`；
  - `Ok(s) if s.kept_original` → `self.notice = Some(t!("excel.kept_original", name = name))`；
  - `Ok(s)` → `self.notice = Some(t!("excel.done", name = name, before = format_size(s.before), after = format_size(s.after), percent = format!("{:.1}", saved_pct)))`，并走与 `handle_compress_done` 相同的**列表刷新**路径（不选中新文件、不写撤销历史；**不调用** `finish_new_file`）。
- banner：`explorer_view.rs` 的 `match job.kind`（:2409-2422，穷尽匹配，编译器强制）加 `CompressExcel => (Icon::Zip, t!("toast.compress_excel", name = job.name))`。
- `op_center::op_icon`：`"op.compress_excel" => Icon::Zip`。
- 可选：`Job::detail()` 的 queued 特判（op_center.rs:213）把 `"op.compress_excel"` 并入归档队列语义。

### 4.6 本地化 key 清单

`crates/app/locales/app.yml`（每 key 7 语言）：
- `menu.compress_excel`（静态「压缩 Excel」）
- `access.compress_excel`（助记字母）
- `menupref.compress_excel` / `menupref.compress_excel_note`
- `op.compress_excel`
- `toast.compress_excel`（`%{name}`）
- `excel.title`
- `excel.tier`
- `excel.tier_lossless` / `excel.tier_balanced` / `excel.tier_extreme` / `excel.tier_custom`
- `excel.max_width`
- `excel.quality`
- `excel.png_to_jpeg`
- `excel.keep_hidden`
- `excel.start`
- `excel.close`
- `excel.done`（`%{name} %{before} %{after} %{percent}`）
- `excel.kept_original`（`%{name}`）
- `excel.cancelled`
- `excel.busy`（`%{name}`）
- `excel.failed`（`%{name} %{error}`）

`crates/core/locales/core.yml`（每 key 7 语言）：`excel.not_xlsx`、`excel.too_large`、`excel.encrypted`、`excel.not_zip`、`excel.read_failed`、`excel.write_failed`、`excel.xml_failed`、`excel.backup_failed`、`excel.replace_failed`。

## 5. 失败语义矩阵

| 场景 | core 结果 | 磁盘状态 | app 表现 |
|---|---|---|---|
| 成功变小 | Ok, kept=false | 原文件=压缩版，`.bak`=原件 | 提示 done，刷新列表 |
| 未变小 | Ok, kept=true | 原文件不变，无 `.bak`，无临时文件 | 提示 kept_original |
| 取消 | Ok, cancelled=true | 原文件不变，Work 已删 | banner/OpCenter 显示已取消，提示 cancelled |
| 加密/损坏 | Err(Encrypted/NotZip) | 原文件不变 | error 提示 |
| 备份失败 | Err(Backup) | 原文件不变，Work 已删 | error 提示 |
| 替换失败 | Err(Replace) | 回滚后原文件不变 | error 提示 |
| 同文件二次触发 | — | — | 提示 busy，不排队 |
| 超限文件 | Err(TooLarge) | 未读取 | error 提示 |

## 6. 兼容与回滚

- 不改 settings.json 结构；菜单顺序/偏好新 key 由 `menu_order::resolve` 自动插到内置位置，旧配置无需迁移。
- 回滚：core 模块独立可整体移除；app 侧回滚菜单命令、对话框 slot 与事件即可，不触碰既有 op 流程（`ExtractJob.source` 新字段默认 None）。
- 引擎移植缺陷风险集中在复杂工作簿（合并单元格、共享字符串、图片 rels）：以 `.bak` + 负优化 + 失败安全兜底，测试覆盖关键路径。

## 7. 风险与缓解

1. **整包内存**：512 MiB 上限 + 解压总量 2 GiB 上限；超限报错而非 OOM。
2. **图片引用改写不完整** → Excel 打开报修复：单测覆盖 rels/Content_Types；移植保留源实现的全 XML 文本替换策略。
3. **助记键/本地化硬门禁**：`ui_text_comes_from_locales` 与 access 测试会失败；按测试逐项修正，源码字符串用 `\u{}` 转义。
4. **模态生命周期**：必须 `observe_release(source)`（modal-dialogs.md 有历史 bug：提交中关源标签导致永久锁死）。
5. **子代理 150 轮上限**：实现计划已切分为 core / app 两段，分别派发。
