# 实施计划：右键 Excel 文件压缩功能

依据：`prd.md`（R1–R20）、`design.md`、`research/*.md`。
原则：core 先行、可独立验证；app 按「菜单/本地化 → 面板/Workspace → 后台任务 → 测试」分四刀，适配子代理 150 轮上限。

## 0. 命令与环境

- 仓库根：`C:\Users\14244\Desktop\Code\Arke`（bash）。
- core 测试：`cargo nextest run -p arke-core`（或 `cargo test -p arke-core`）。
- app 测试：`cargo test -p arke-app --bin arke -- --test-threads=1 <filter>`；全量 app 套件耗时较长，最后在主会话跑。
- 静态检查：`cargo fmt --all`、`cargo lint`（= `clippy --workspace --all-targets -- -D warnings`，勿加 `--all-features`，仓库根执行）。
- 源码硬门禁：`ui_text_comes_from_locales`（7 语言齐全、无裸 CJK 字面量）、access 助记键测试；出现失败按测试信息修。

## Phase A — core 引擎移植（独立可测）

**产出**：`crates/core/src/excel_compress.rs`、`lib.rs` 一行、`core.yml` 的 `excel.*` 键。

- [ ] A1 新建模块：`//!` 说明动机；`lib.rs` 按字母序加 `pub mod excel_compress;`；`core.yml` 加 `excel.not_xlsx / too_large / encrypted / not_zip / read_failed / write_failed / xml_failed / backup_failed / replace_failed`（7 语言）。
- [ ] A2 公共类型按 design §3.2：`ExcelTrim`、`ExcelImageOptions`、`ExcelOptions`、`ExcelProgress`、`ExcelCompressStats/Summary`、`ExcelCompressError`（thiserror + `t!`，`#[source]` 保留成因）。
- [ ] A3 移植 ZIP 读取 + workbook/rels 解析 + 隐藏表移除链（workbook.xml、rels、Content_Types、sheet 实体与 sheet rels）+ 移除 `docProps/thumbnail.*`、`xl/calcChain.xml` 及关系。
- [ ] A4 移植图片压缩（`image_compress.rs`）：孤立媒体清理、限宽 Lanczos3、JPEG/PNG 重编码、PNG→JPEG（无透明判定/白底 flatten）、改名后改写所有 `.rels`/`.xml` 与 Content_Types；修复源实现「未变小却计数」瑕疵；`image: None` 时仍清孤立媒体。
- [ ] A5 移植 sharedStrings 解析/清理/索引重映射 + worksheet 流式处理（TailOnly/AllEmpty 裁剪、行列坐标重写、`<col>` 重映射、合并单元格重映射、`try_parse_numeric` 类型优化）。
- [ ] A6 实现 `compress_in_place` 外壳（design §3.3）：扩展名/大小校验、OLE 加密检测、work 文件（同目录、唯一、`.partial`）、ZipWriter（entry_order 保序、Deflated level 9）、取消检查点、负优化、`.bak`（`unique_file_name`）、原子替换与回滚、进度回调（bytes/files）。
- [ ] A7 单元测试（design §3.6 的 1–10 条）：`office::fixtures` + `tempfile` 夹具；覆盖裁剪/类型优化/隐藏表/共享字符串/图片/负优化/成功备份/取消/加密/超限。
- [ ] A8 自检：`cargo fmt --all`、`cargo nextest run -p arke-core`、`cargo lint`（core 相关零警告）；公开 API 无 `Result<_, String>`、无 `unwrap`。

**门禁 A（评审点 1）**：core 测试全绿；`excel_compress.rs` 不依赖 GPUI；错误文案全部 `t!("excel.*")` 且 7 语言齐全；确认无 `std::sync::Mutex`。

## Phase A 实施记录（2026-12-11 完成）

- 交付：`crates/core/src/excel_compress.rs`（约 3100 行，含 17 个测试）、`lib.rs` 注册、`core.yml` 9 个 `excel.*` 键（7 语言已脚本校验）。
- 验证：`cargo test -p arke-core excel_` → 17 passed；全量 core 618 passed / 2 failed / 10 ignored，失败为环境相关既有用例（`net::tests::unreachable_hosts_are_reported_quickly`、`sort::tests::sorting_while_type_names_arrive_is_a_total_order`，单独跑可通过）；新模块 clippy 零告警；`cargo check -p arke-app --bin arke` 通过。
- 与 design.md 的偏差（均评审接受）：
  1. 进度 `done = 重写字节/2 + 写回字节/2`（两阶段各半，进度条不提前满格）。
  2. Content_Types 处理增强：`[Content_Types].xml` 无文件名，源实现的文本替换永不会命中；改为按扩展名新增/改名 `<Default>` 条目。
  3. 「未变小则保留原图」扩大到转换场景（tiff→jpg、gif→png、png→jpg 变大也保留）。
  4. 测试夹具用 `Stored` 压缩构造输入（避免 Deflate level 6 与 level 9 等长导致结果不确定）；图片用例用 `office::fixtures::package`。
  5. `SheetMeta` 去掉未用的 `name` 字段；`MAX_TOTAL_BYTES = 2 GiB` 为私有常量；工作文件用 `.名.pid-序号.xlsx.partial` + `create_new` 重试一次（设计 §3.5 允许）。
  6. 取消点额外覆盖「写回过程中每条目」；内部错误串一律英文（XML detail 只经 `%{error}` 呈现）。

## Phase B — app 菜单、顺序与本地化

**产出**：菜单项可见、可点击（先发事件），顺序/偏好/访问键测试通过。

- [ ] B1 `explorer_menu.rs`：`MenuCommand::CompressExcel`；`glyph_for => Icon::Zip`；`build_menu` 在 `!search_mode` 块内按「单选 + 非目录 + 扩展名 xlsx（忽略大小写）」push `item(lab("compress_excel", t!("menu.compress_excel")), None, C::CompressExcel)`；`run_menu_command` 分支 `cx.emit(ExplorerEvent::CompressExcel { path })`；`pref_key => Some("compress_excel")`；`local_only` 加该命令。
- [ ] B2 `menu_order.rs`：`DEFAULT` 改 `[&str; 23]`，`"archive"` 后插 `"compress_excel"`；`workspace_menuprefs.rs`：`MENU_PREFS` 在 archive 后插行（icon `Icon::Zip`、label `menupref.compress_excel`、note `menupref.compress_excel_note`、switch id `menu-pref-compress_excel`）。
- [ ] B3 access 测试表：`access_tests::MENUS` 加 `file_xlsx` 行、`LABELS` 加 `compress_excel=menu.compress_excel`；`access.compress_excel` 的 7 语言字母按「菜单内唯一 + 西文出现在标签」选定。
- [ ] B4 `app.yml`：本轮先加 `menu.compress_excel`、`access.compress_excel`、`menupref.compress_excel(_note)`、`op.compress_excel`、`toast.compress_excel`；`excel.*` 面板/提示键可同批一次加齐（design §4.6 全表，7 语言）。
- [ ] B5 `explorer.rs`：`ExplorerEvent::CompressExcel { path }`（编译占位；Workspace 处理在 Phase C）。
- [ ] B6 自检：`cargo fmt --all`；`cargo test -p arke-app --bin arke -- --test-threads=1 ui_text_comes_from_locales`；access 相关测试（`no_two_items_of_a_menu_share_an_access_key` 等）；`cargo lint`。

**门禁 B（评审点 2）**：本地化/访问键/顺序测试全绿。

### Phase B 实施记录（2026-12-11 完成）

- 改动：`MenuCommand::CompressExcel`（:135）、`glyph_for` 合并 arm `C::Compress | C::CompressExcel => Icon::Zip`（clippy `match_same_arms`）、`build_menu` 单 `.xlsx` 条件（:2163-2178）、`run_menu_command` 发 `ExplorerEvent::CompressExcel { path }`、`pref_key`/`local_only`、`menu_order::DEFAULT` 23 项、`MENU_PREFS` 新行、`ExplorerEvent` 变体 + Workspace 空占位 arm（Phase C 替换）、app.yml 23 个新 key × 7 语言。
- access 字母（同菜单唯一 + 西文在标签内）：en/zh-TW/zh-CN/es/ja = `E`，de = `C`，pt-BR = `T`（建议的 x 与 reveal/delete 冲突）。
- `access_tests::MENUS` 新增 `file_xlsx`，`LABELS` 增加映射；`more_menus()` 的 SELECTION 纳入 `file_xlsx`。
- 验证：access 32 passed；menupref `every_entry_has_its_row` ok；menu 197 passed；本地化守卫与基线逐字一致（仅既有 `tests_quick_look_text.rs:239/242` 两行失败）；复刻脚本核对 23 key × 7 语言齐全（missing=[]/incomplete=[]）。
- 门禁 B 由主会话复核：access 32 passed、menupref ok、守卫测试无新增失败。

## Phase C — 选项面板 + Workspace

**产出**：点击菜单弹出模态，可切档位/参数，提交回调可用。

- [ ] C1 新建 `crates/app/src/compress_excel.rs`：`ExcelTier`/`ExcelChoice`、`CompressExcelEvent::{Submit, Closed}`、`CompressExcelDialog`（默认 Balanced/800/85/png=false/keep_hidden=true；手动改动 → 自定义；无损禁用图片区）；Render 照抄 `batch_rename.rs` 的 veil+panel 结构（`Role::Dialog`、Esc、`stop_propagation`、主题令牌）；`#[cfg(test)]` 钩子（set_tier/set_width/set_quality/toggle_png/toggle_keep_hidden/submit_for_test/choice_for_test）。
- [ ] C2 `main.rs` 加 `mod compress_excel;`。
- [ ] C3 `workspace.rs`：`CompressExcelSlot { dialog, _events, _source }`、字段 `compress_excel: Option<…>`、`on_explorer_event` 分支、`open_compress_excel`（单例早退、`observe_release(source)`、`subscribe_in` 处理 Submit/Closed、Submit 后清 slot 并 `source.update(start_compress_excel)`）、根 children 渲染、测试钩子 `compress_excel_for_test`。
- [ ] C4 面板内所有文案走 `excel.*`；控件禁用态视觉可辨（仅令牌）。
- [ ] C5 自检：编译通过；`cargo test -p arke-app --bin arke -- --test-threads=1 compress_excel`（面板基础用例可在 Phase E 补）。

**门禁 C（评审点 3）**：模态能打开/关闭/提交，Esc 与 veil 行为正确，无裸 CJK。

## Phase D — 后台任务与结果

**产出**：真正执行压缩、进度/取消/完成提示、列表刷新。

- [ ] D1 `explorer_menu.rs`：`ArchiveKind::CompressExcel`（`verb()` 加分支）+ `ExplorerJob.source: Option<PathBuf>`（既有 3 个构造点补 `None`）；`start_compress_excel`（busy 去重 → `OpCenter::begin("op.compress_excel")` → `queue_archive_job("compress-excel")` → 线程内 `compress_in_place`，`ExcelProgress` 映射 `ExtractProgress`）。
- [ ] D2 `explorer.rs`：`AppEvent::CompressExcelDone { job, result, name }` + `handle_event` 分发；`handle_compress_excel_done`（finish/error/notice/refresh；不调用 `finish_new_file`）。
- [ ] D3 `explorer_view.rs` banner 穷尽 match 加 `CompressExcel`；`op_center::op_icon` 加 `"op.compress_excel" => Icon::Zip`；可选把 queued 特判纳入。
- [ ] D4 自检：`cargo fmt --all`、编译、`cargo lint`。

**门禁 D（评审点 4）**：手动运行 `cargo arke`，用一个临时 .xlsx 走完整流程：面板 → 压缩 → 列表大小更新 → `.bak` 存在；取消一次确认原文件不变。

### Phase C+D 实施记录（2026-12-11 完成）

- 新增 `crates/app/src/compress_excel.rs`（508 行）：`ExcelTier/ExcelChoice/CompressExcelEvent/CompressExcelDialog`，默认 Balanced（800/85/png=false/keep_hidden=true），档位联动、手动参数→自定义、无损禁用图片区，veil+panel 照 batch_rename，测试钩子齐全。
- `workspace.rs`：`CompressExcelSlot { dialog, view: WeakEntity<Explorer>, path, _events, _source }`、`open_compress_excel`、渲染、`compress_excel_for_test`。
- `explorer_menu.rs`：`ArchiveKind::CompressExcel` + verb、`ExtractJob.source: Option<PathBuf>`（既有 3 处构造补 None）、`start_compress_excel`（同文件去重→OpCenter begin→queue→线程内 `compress_in_place`）、`handle_compress_excel_done`（finish/notice/error/`reload_if_showing`，不走 finish_new_file）、`compress_excel_done_for_test`。
- `explorer.rs`：`AppEvent::CompressExcelDone` + 分发；`explorer_view.rs` banner 穷尽 match；`op_center.rs` op_icon + queued 特判。
- 偏差（评审接受）：slot 用 `WeakEntity<Explorer>`（强句柄会阻止源 tab 释放，违反 modal-dialogs 契约）；PNG→JPEG/保留隐藏表用 toggle chip 而非滑轨；`on_explorer_event` 加 `#[allow(clippy::too_many_lines)]`；`saved_pct` 用 saturating_sub。
- 验证（主会话复核）：`cargo check` 通过；`compress` 19、`merge_pdf` 8、`access` 32、`menupref` 1、`ops_panel` 3 全过；守卫测试仅既有基线 2 行。真实 GUI 冒烟留给 Phase E 后主会话。

## Phase E — 测试与收尾

- [ ] E1 新建 `crates/app/src/tests_compress_excel.rs`（`tests.rs` 注册 `#[path]`）：
  - 菜单可见性：单选 .xlsx 出现；.xls/.csv/文件夹/多选/混合不出现（仿 `tests_merge_pdf.rs`）；
  - 面板：打开、默认均衡、切档位联动禁用态、手改参数显示自定义、提交；
  - 成功：真实 %TEMP% 沙箱文件压缩后原文件变小、`.bak` 内容=原件、列表刷新、OpCenter Done（`finished_jobs`）；
  - 负优化：噪声文件 → `kept_original` 提示、无 `.bak`；
  - 取消：`cancel_extract()` → cancelled 提示、原文件未动、无 `.partial`；
  - 失败：`compress_excel_done_for_test(Err(...))` → `v.error` 有值（仿 `tests_compress.rs`）。
- [ ] E2 全量验证（主会话）：
  1. `cargo fmt --all`
  2. `cargo lint`
  3. `cargo nextest run -p arke-core`
  4. `cargo test -p arke-app --bin arke -- --test-threads=1`（全量；耗时可控则加 `cargo nextest run --workspace`）
  对比既有基线（当前 app/core 用例数），确认无回归。
- [ ] E3 手工冒烟：`cargo arke` → 示例 xlsx（含图片/隐藏表/空行）→ 三档位各压一次；同时在 Excel 打开产物确认无修复提示（如本机有 Excel）。
- [ ] E4 收尾：更新 spec（如有新约定，例如 `excel-compress.md` 契约）、`task.py finish`/归档按 Trellis Phase 3 执行。

## 子代理派发建议

- 第一刀：Phase A（core），单一 `trellis-implement`，预算约 60–80 轮；结束后主会话跑门禁 A。
- 第二刀：Phase B+C（菜单+面板+Workspace），单一 `trellis-implement`，预算约 70–90 轮。
- 第三刀：Phase D+E1（后台任务+测试），单一 `trellis-implement`，预算约 60–80 轮；E2 全量套件由主会话执行（记忆：全量 app 套件慢）。
- 每次派发提示词以 `Active task: .trellis/tasks/12-11-excel-compress-menu` 开头，并附对应 JSONL 上下文。

## 回滚点

- 每个 Phase 结束都是一个回滚点（改动可按文件回退）。
- 若 Phase A 移植在复杂工作簿上出现无法短期修复的解析问题：保留 core 骨架、用 `feature gate` 关闭菜单入口不可行（无 settings 开关设计），改为回滚 app 接线，core 模块保留但不在菜单暴露，记录问题后另开任务。

## 风险提醒（执行时对照）

- `ui_text_comes_from_locales` 是硬门禁：源码字符串禁 CJK（`\u{}` 转义），`tn!` 需 `_one/_other`。
- `Icon` 宏变体需要 SVG 文件；本方案复用 `Icon::Zip`，无需加资源。
- `ExtractJob` 字段多为模块私有；新函数放在 `explorer_menu.rs` 内可直接构造。
- 原地修改**禁止**走 `finish_new_file`（会写撤销=删除并触发重命名）。
- `std::sync::Mutex/RwLock` 禁用；并发用 `parking_lot`。
