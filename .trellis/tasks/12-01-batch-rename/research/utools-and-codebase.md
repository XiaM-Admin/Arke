# Research: uTools「批量重命名」与 Arke 现有架构

## 1. uTools「批量重命名」插件 (v2.2.1) 界面与功能调研

来源：`https://www.u-tools.cn/plugins/detail/%E6%89%B9%E9%87%8F%E9%87%8D%E5%91%BD%E5%90%8D/` 及官方 6 张预览截图。

### 1.1 顶部模式页签（用户已确认排除「智能重命名」）
1. **查找替换**：
   - 输入框：「查找」（含下拉/匹配选项，如正则/区分大小写等） → 「替换成」
   - 选项勾选框：「替换文件扩展名」（未勾选时仅作用于主文件名 stem）
   - 「+ 添加替换规则」按钮：支持串行叠加多条查找替换规则
2. **插入内容**：
   - 「内容」分段切换：`文本` | `序号` | `文件信息`
   - 「位置」分段切换：`开头` | `指定位置` | `末尾`
   - 参数区随内容/位置动态展示（如固定文本输入、序号参数、文件信息字段、插入字符位置）
3. **自动编号**：
   - 「序号前面字符」输入框
   - 中间配置区：「开始序号」、「序号类型」（下拉，如阿拉伯数字等）、「固定位数」（补零位数）
   - 「序号后面字符」输入框
   - 预览效果：按主文件名整体重构为 `<前面字符><格式化序号><后面字符>.<原扩展名>`
4. **手动编辑**：
   - 顶部提示：「提示：粘贴多行文本(如 Excel 复制的列)，将自动向下批量替换」
   - 右侧新文件名列表变为逐行可编辑输入框，支持单行修改与从当前聚焦行起按多行剪贴板文本向下填充

### 1.2 共用文件列表与底栏
- 文件列表行：文件图标 | 原文件名 | 状态圆点（有变更时高亮橙色；冲突/非法名可扩展警示） | 新文件名预览/编辑 | `×` 从列表移除
- 底栏操作区：添加文件夹按钮、添加文件按钮、清空/重置类按钮、排序按钮（如 `排序 - 按名称升序`）、`已选 N 个文件` 计数、主操作按钮「执行重命名」

---

## 2. Arke 代码库现有能力锚点

- **右键菜单与多选**：
  - `crates/app/src/explorer_menu.rs`：`Explorer::build_menu`（L1932）区分空选（背景菜单）、`single = targets.len() == 1` 与多选；底栏动作按钮 `MenuEntry::Actions` 包含 `MenuCommand::Rename`（L2238–L2242）。
  - `crates/app/src/menu_order.rs` + `crates/app/src/workspace_menuprefs.rs`：支持菜单项在 `Settings > Context menu` 中排序与隐藏开关；`explorer_menu.rs` `pref_key`（L4501）与 `order_slot`（L4538）负责映射。
  - `explorer_menu.rs` `local_only`（L4551）与 `remote_menu`（L4576）控制远程目录可用命令（注意 `RenameMany` 在 `remote_shell.rs` 已实现，原则上本地和远程均可重命名）。
- **现有批量重命名底层**：
  - `crates/app/src/explorer_ops.rs`：`commit_batch_rename`（L1422）目前为 F2 / 单按钮多选提供资源管理器式 `stem (1), (2)` 统一重命名，生成 `FileOp::RenameMany`。
  - `crates/app/src/shell.rs`：`FileOp::RenameMany { items: Vec<(PathBuf, String)> }`（L485）及 `redo_of`（L568），支持单步撤销/重做（`UndoHistory` / `RedoStack`）。
  - `crates/app/src/win_fileops.rs`（L1237）与 `crates/app/src/remote_shell.rs`（L801）均已实现 `FileOp::RenameMany`。
- **校验与依赖**：
  - `crates/core/src/path.rs`：`validate_file_name`（L360）及 `NameError`（空名、非法字符、结尾点/空格、超 255 字符、Windows 保留设备名）。
  - `Cargo.lock` 已包含 `regex`（L5888）；`crates/core/Cargo.toml` 已包含 `jiff`（日期时间处理）。
- **应用内模态框范式**：
  - `crates/app/src/workspace_tabcompare.rs`：`TabCompareResultDialog`（挂在 `Workspace` 上、带遮罩/a11y/Esc 关闭/虚拟列表与测试 hook）可作为交互模态窗参考。**注意：该文件当前为未提交 WIP**（git 未跟踪），开工前需先落地或改用 `theme::veil/overlay/elev_3` 独立实现。
  - `crates/app/locales/app.yml`：使用 `rust-i18n`，需补齐多语言文案（`en`, `zh-TW`, `zh-CN`, `de`, `es`, `pt-BR`, `ja`）。

## 3. 评审补证（2026-12-01 修订）

- **Fs 通道已覆盖远程**（修正评审初稿的说法）：`Services.fs` 是 `arke_remote::RoutingFs`（main.rs:643–653），`impl Fs for RoutingFs` 的 `read_dir` 对远程 URL 走 `remotes.list`（crates/remote/src/routing.rs:35–47）。因此 sibling 加载统一用 `Fs::read_dir`；但草稿中的 `Fs::list` 这个 API 名确实不存在。
- **远程无撤销**：`RemoteShell::file_op_tracked` 对 `touches_remote(op)` 的操作返回 `None` undo（remote_shell.rs:1025–1033）；`RemoteShell::undo` 仅委托 inner（本地）。批量重命名的远程部分沿用此现状。
- **改名 undo 的实际生成机制**：`win_fileops::perform_tracked` 由进度 sink 的 `Done::Relocated { from, now }` 生成 `PutBack`（win_fileops.rs:565–590）；`redo_of` 按 `PutBack` 反推已完成子集（shell.rs:536–575）。staging 阶段化必须让临时事件不进 undo 表。
- **菜单锚点**：`menu_order::DEFAULT` 为定长 20 项（menu_order.rs:20–40），`every_entry_has_its_row` 断言 `MENU_PREFS` 键集合与 `DEFAULT` 等长同序（workspace_menuprefs.rs:987）；`Icon::Rename` 已存在（assets.rs:56，`assets/icons/rename.svg`）。
- **依赖现状**：根 `[workspace.dependencies]` 无 `regex`（需新增，Cargo.lock 已有该 crate）；`unicode-segmentation` 已在 workspace deps（app 使用），core 未用——插入位置的字符索引按 Unicode 标量实现，不新增依赖。
- **测试与构建**：`arke-app` 无 `[lib]` 目标（仅 `[[bin]] arke`，Cargo.toml:10），验证命令不得用 `--lib`；`ui_text_comes_from_locales`（tests.rs:6607 起）扫描 `src/*.rs` 全部文件、仅按精确名跳过 `tests.rs`，且字符串字面量禁 CJK——新测试文件同样受约束。访问键/菜单/主题守卫分别在 explorer_menu.rs:5101/5139、tests.rs:6435。
