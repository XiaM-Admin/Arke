# Technical Design: Batch File Rename

> 2026-12-01 修订：按评审意见收敛全部未决项，删除草稿期探索文本。以下决策为最终版；实现若需偏离，先改本文再改码。

## 0. 已定决策（评审收敛项）

1. **图标**：复用 `Icon::Rename`（已有 `assets/icons/rename.svg`，assets.rs:56），不新增 SVG。
2. **菜单槽位**：`menu_order::DEFAULT` 中 `"batch_rename"` 紧随 `"move_new_folder"` 之后（菜单项操作组）；`MENU_PREFS` 同步同位。
3. **手动编辑粘贴**：目标列编辑的是**完整文件名**；粘贴多行 = 从聚焦行起逐行**原样整名替换**，不自动补扩展名，行数不足只填可用行，多余行与 Excel 末尾空行忽略。删除草稿中的 `keep_ext_if_omitted` 参数。
4. **大小写转换**：从单条规则上移，作为查找替换配置的一项整体后处理（作用于全部规则应用完毕后的工作区文本）。
5. **staging 规划器归属**：纯函数 `plan_execution` 放在 `arke-core::batch_rename`；各 Shell 只负责按阶段执行。
6. **撤销方案**：保留 `Undo::PutBack`，不新增枚举变体；在 `win_fileops` 内实现"按最终结果映射 undo + PutBack 环形 staging"。
7. **远程撤销**：不实现。沿用全应用现状——远程文件操作不记录 undo（`RemoteShell::file_op_tracked` 对远程返回 `None`，remote_shell.rs:1025–1033）。批量重命名对远程同样只执行、不提供 Ctrl+Z。
8. **混合本地/远程批次**：`Explorer::run_batch_rename` 按位置拆成两个子操作依次执行（本地带撤销、远程无撤销），不引入跨位置单操作。
9. **远程校验**：远程条目同样用 `validate_file_name` 做保守校验（保持文件名可移植）；服务端最终拒绝在执行阶段以失败列表反馈。
10. **sibling 数据通道**：统一走 `Fs::read_dir`（`Services.fs` 是 `RoutingFs`，远程经 `arke_remote::Remotes` 路由，routing.rs:35），后台线程加载；草稿中的 `Fs::list` 不存在。

## 1. 纯规则引擎 — `crates/core/src/batch_rename.rs`

零 UI/OS 依赖；`regex` 新增为 workspace 依赖（`Cargo.lock` 已有该 crate），复用 `jiff`（core 已依赖）与 `crate::path`、`crate::sort::natural_cmp`。

### 1.1 核心类型

```rust
RenameItem { id: u64, path: PathBuf, name: String, is_dir: bool, size: u64,
             modified: Option<SystemTime>, created: Option<SystemTime> }
RenameMode  { FindReplace, Insert, Numbering, Manual }
CaseTransform { None, Lowercase, Uppercase, TitleCase }
FindReplaceRule { find: String, replace: String, use_regex: bool, case_sensitive: bool }
FindReplaceConfig { rules: Vec<FindReplaceRule>, include_extension: bool, case_transform: CaseTransform }
InsertContent { Text(String), Sequence(NumberSpec), Metadata(MetadataField) }
MetadataField { ModifiedDate, ModifiedDateTime, CreatedDate, ParentFolder, Extension }
InsertPosition { Start, At { after: usize, from_end: bool }, End { include_extension: bool } }
InsertConfig { content: InsertContent, position: InsertPosition }
NumberStyle { Arabic, LowerAlpha, UpperAlpha, ChineseLower }
NumberSpec { start: i64, step: i64, width: usize, style: NumberStyle }
NumberingConfig { prefix: String, suffix: String, number: NumberSpec }
RenameSort { Initial, NameAsc, NameDesc, ModifiedAsc, ModifiedDesc, SizeAsc, SizeDesc }
PreviewRow { id: u64, old_name: String, new_name: String, status: RowStatus }
RowStatus { Unchanged, Changed, InvalidName(NameError), ConflictDuplicateBatch, ConflictExisting, RegexError }
RenameStep { from: PathBuf, to_name: String, staged: bool }
```

约束：`NumberSpec.start >= 0`、`step >= 1`（UI 钳制）；`width` 只对 `Arabic` 补零；`LowerAlpha`/`UpperAlpha` 用双射 26 进制（`a..z, aa..az, ba..`，值域 `>=1`）；`ChineseLower` 输出 `一二三…十…百…`（值域 `0..=9_999_999_999`，超出回退阿拉伯数字）。

### 1.2 名称拆分

与 `path::rename_selection`（path.rs:420）保持一致：目录整体为 stem、ext 为空；仅含一个前导点的隐藏文件（`.gitignore`）整体为 stem；其余 `rsplit_once('.')`。扩展名含点（`.png`），stem 不含。

### 1.3 各模式求值（作用于工作区文本）

- **查找替换**：工作区默认 stem；`include_extension=true` 时为完整文件名。规则按顺序串联；**一律走正则引擎**——文本模式用 `regex::escape(find)`，`case_sensitive=false` 时 `RegexBuilder::case_insensitive`；文本模式替换用 `NoExpand`，正则模式支持 `$1` 捕获展开。任一规则编译失败 → 横幅 + 全部变更行 `RegexError`。全部规则后应用一次 `case_transform`（TitleCase = 以空白/-/_ 分隔的每词首字符大写）。
- **插入内容**：`Start` 在 stem 头；`At { after, from_end }` 按 **Unicode 标量（char）边界**计数，从 0（开头）或从尾反向计，越界钳位；`End` 插入 stem 尾（ext 之前），`include_extension=true` 时插入完整名之后。`Sequence` 的序号取该行在当前列表顺序中的下标；`Metadata` 格式：`ModifiedDate`=`%Y%m%d`，`ModifiedDateTime`=`%Y%m%d%H%M%S`，`CreatedDate`=`%Y%m%d`（本地时区，jiff），`ParentFolder`=父目录名，`Extension`=原扩展名去点；缺值（如搜索结果的 created、文件夹的 ext）为空串。
- **自动编号**：`prefix + 格式化序号 + suffix` **整体替换 stem**，保留原扩展名；序号取当前列表顺序下标。
- **手动编辑**：行内输入完整目标名（见 §0.3 决策）；`apply_multiline_paste(items, edits, start_row, clipboard_text)` 只做整名原样填入（按 `\r\n|\n|\r` 分行、去行尾 `\r`、忽略末尾空行、多余行丢弃）；`reset_row/reset_all` 恢复为当前名称。

### 1.4 校验与行状态判定（唯一权威规则）

对每个条目计算最终名 `n_i`，按以下**优先级**赋状态（高优先命中即止）：

1. `RegexError`：配置级错误，作用于所有"变更行"。
2. `InvalidName`：`validate_file_name(&n_i)` 失败（path.rs:360；`NameError` 的 Display 已本地化，直接复用）。
3. `ConflictDuplicateBatch`：同父目录内，最终名小写重复的行（≥2 行涉及）。**未变更行不计入自身错误**，但它的最终名参与计数——其他行目标与未变更行同名时，违规落在变更行。
4. `ConflictExisting`：目标（小写）存在于 `existing_siblings[parent]`，且不属于"本批中正离开该名字的源"：
   - `leaving[p]` = 同父目录中"旧小写名 ≠ 最终小写名"的批内条目旧名集合；
   - 命中 `existing_siblings[p]` 且不在 `leaving[p]`，并且不是该行自身的大小写变更（`old.to_lowercase() == new.to_lowercase()` 且无他人同目标）→ `ConflictExisting`。
   - 该规则自然放过：`a↔b` 互换、`1→2, 2→3` 链（前提目标名空闲）、`A.txt→a.txt` 纯大小写变更；并正确把"目标撞上未变更批内条目"报为冲突。
5. 其余：最终名 ≠ 原名 → `Changed`；相等 → `Unchanged`。

大小写比较统一 `to_lowercase()`（Unicode）；比较路径时对 `parent` 做规范化。

### 1.5 执行规划器

`plan_execution(rows, siblings) -> Vec<RenamePhase>`（`RenamePhase = Vec<RenameStep>`），阶段按序执行：

- **重叠检测**：变更行的目标小写路径 == 另一行的**源**小写路径（排除自身纯大小写变更）→ 该源必须先行腾挪。得到 `must_vacate` 集。
- **阶段 0（仅当 `must_vacate` 非空）**：把每个待腾挪源改为同目录唯一临时名 `__arke_rename_<pid>_<n>__`，用 `path::unique_name` 在"目录已知兄弟名 + 已选临时名"上探测，`staged=true`。任何环/链（`a↔b`、`1→2,2→3`）都在此解耦。
- **最终阶段**：所有变更行 from（腾挪过则用临时路径）→ 最终名。若存在**父子同选**（某变更条目的祖先目录也是变更条目），按父目录深度降序分批，每批一个阶段（先子后父）；否则单阶段。同一阶段内条目互不构成路径依赖（环已在阶段 0 解耦）。
- **失败语义**：某阶段失败 → 中止后续阶段；若失败发生在最终阶段之前的腾挪阶段，对已腾挪项尽力回滚（临时名 → 原名）后报错。返回已到达最终名的条目集合，供 undo/重做与 UI 汇总。

## 2. 执行、撤销与重做

### 2.1 本地 `RenameMany`（win_fileops.rs:1237 重构）

- 按 `plan_execution` 的阶段逐个执行，**每个阶段一个独立 `IFileOperation`**（逐条 queue 后 `PerformOperations`），不再把所有 RenameItem 塞进同一操作——阶段边界即顺序保证。
- **undo 映射**：执行前建 `final_lower_path -> 原始 PathBuf` 表；`undo_from`（win_fileops.rs:565–590，基于 sink 的 `Done::Relocated`）只接受 `now` 命中该表的最终改名事件，转成 `PutBack { now: 最终路径, parent: 原父目录, name: 最终名 }`；`staged` 临时事件不产生 undo。部分失败/取消时自然只记录已完成项；`redo_of`（shell.rs:536）按 PutBack 反推已完成子集，语义不变。
- `ExplorerOps` / `FakeShell`（tests.rs）按同一阶段协议实现，保证 GPUI 测试与真实路径一致。

### 2.2 远程 `RenameMany`（remote_shell.rs:801）

按相同阶段序列逐条 `remotes.rename`（顺序执行即阶段保证）；**不记录 undo**（现状，remote_shell.rs:1025–1033），文档与 UI 明示远程批次无 Ctrl+Z。

### 2.3 `Undo::PutBack` 执行加固（win_fileops.rs:1037 `undo_with`）

- 条目按 `parent` 深度**升序**排序（先父后子）。
- 环形/链式检测：若某条的恢复目标（`parent.join(name)`）小写等于另一条的 `now` 小写 → 先阶段 1 把相关 `now` 移到同目录临时名，再阶段 2 全部恢复；否则单阶段直接 `MoveItem`。
- 回收站恢复（`recycle_restore`，shell.rs:1018）无从触发 staging：其 `now` 是 bin 内解析名，恢复目标是原位置，二者不可能互为目标 → `forget_recycled` 与 bin 簿记逻辑不变。`Move` 撤销的换目录环（如 `A/x→B、B/x→A`）被同一检测覆盖。
- 目标被"批外"文件占用时不 staging，保持现有系统冲突处理。

## 3. 菜单、排序设置与本地化

- `MenuCommand::BatchRename`；`explorer_menu.rs` 的 `build_menu`（:1932）在 `targets.len() >= 2` 时加入独立菜单行，普通/树形/搜索视图共用；**搜索模式下启用**（底栏 `C::Rename` 在搜索模式禁用，此处是搜索页唯一改名入口）。
- `menu_order::DEFAULT`（:20）与 `workspace_menuprefs::MENU_PREFS`（:55）在 `"move_new_folder"` 后插入 `"batch_rename"`（`every_entry_has_its_row` 断言两者等长同序，workspace_menuprefs.rs:987）；`pref_key`（:4501）/`order_slot`（:4538）映射；`"batch_rename"` 可隐藏（非 CORE），不进 `local_only`（:4551，远程可用）。
- 新本地化键（7 语言齐全，键命名空间 `batch_rename.*`）：
  - `menu.batch_rename`、`access.batch_rename`（访问键需通过 `no_two_items_of_a_menu_share_an_access_key`（:5101）与 `every_letter_of_a_western_language_is_in_its_label`（:5139），并把 `batch_rename` 加入测试 `MENUS`/`LABELS`）；
  - `menupref.multi`（新键，如 "When multiple items are selected"）与 `menu-pref-batch_rename` 开关；
  - 弹窗全部文案：`batch_rename.tab.*`、`batch_rename.opt.*`、`batch_rename.status.*`、`batch_rename.action.*`、`batch_rename.notice.*`。非法名提示直接用 `NameError` 的既有本地化。

## 4. 弹窗 UI（`crates/app/src/batch_rename.rs`）

仅用 `theme::*` token 与 `t!(...)` 键（受 `ui_code_uses_theme_tokens`（tests.rs:6435）与 `ui_text_comes_from_locales`（tests.rs:6607）守护）。布局（对齐 uTools 去 LLM）：

1. **页头**：标题「批量文件名更改」+ 关闭 `×`（Esc 同）。`Role::Dialog`（参照 workspace_tabcompare.rs:290/1704）。
2. **4 个模式页签**：查找替换 / 插入内容 / 自动编号 / 手动编辑，切换即重算预览。
3. **规则区**（按页签）：
   - 查找替换：规则行（查找 / 替换为输入框、`Aa` 区分大小写、`.*` 正则开关、`×` 删除，>1 条时可删）；配置行：替换文件扩展名开关、大小写转换选择（不改变/全小写/全大写/首字母大写）、`+ 添加替换规则`。
   - 插入内容：内容分段（文本/序号/文件信息）+ 位置分段（开头/指定位置/末尾）；随选渲染参数：文本输入；序号 start/step/width/style；文件信息字段下拉；指定位置的 `after` 数字 + 从末尾算开关；`包含扩展名`（仅末尾时可见）。
   - 自动编号：左「序号前面字符」/ 中（开始序号、序号类型、固定位数）/ 右「序号后面字符」三栏。
   - 手动编辑：提示横幅 +「从当前名称重置」；新名列为行内 `TextInput`，拦截含 `\n` 的粘贴走 `apply_multiline_paste`。
4. **预览列表**（`uniform_list`，workspace_tabcompare.rs:1576 同款虚拟化）：行 = 类型图标 | 原名称（跨目录/搜索时附相对路径副标签）| 状态点（变更 accent / 冲突或非法 danger / 未变 muted）| 新名称（手动模式为输入框）| `×` 移除。
5. **底栏**：添加文件夹 / 添加文件（**任一行来自远程时禁用并提示**，picker 只能选本地；chosen 文件夹展开其直接子项去重加入）、重置规则、排序选择（初始顺序/名称↑↓/修改时间↑↓/大小↑↓）、统计「已选 N 项 · 变更 M 项 · 冲突 K 项」；右侧次按钮「应用」、主按钮「执行重命名」。
6. **门禁**：存在 `RegexError`/`InvalidName`/冲突行、任一父目录 sibling 尚未加载完成、或 `submitting` 时，两个执行按钮禁用；行内错误以文字标签展示（不用 tooltip 独担）。

## 5. 接线与数据流

- `Explorer` 点击菜单项 → 由当前选择（`selected_hits()`（explorer_search_select.rs:97）或 `view()`+`model.path`，保持显示顺序）构造 `RenameItem` 列表；当前文件夹的兄弟名直接取自 `model.entries`（explorer.rs:745）缓存。
- 发 `ExplorerEvent::BatchRename { items }`；`Workspace`（持有 `Services`）用 `Arc::clone(&services.fs)` 构造 `BatchRenameDialog` 并挂成遮罩模态（`theme::veil()` + `.occlude()` + `theme::overlay()` + `theme::elev_3()`，workspace.rs:471 的 `tab_compare_result` 同型 `Option<(Entity<_>, Subscription)>`）。
- **sibling 加载**：弹窗对每个未缓存父目录后台线程 `fs.read_dir()`（RoutingFs 同时覆盖本地与远程），结果回填 `siblings: HashMap<PathBuf, HashSet<String>>` 并从 `pending` 移除；加载完成前执行按钮禁用（§4.6）。
- **提交**：弹窗发 `BatchRenameEvent::Submit { items, close_on_done }` → `Workspace` 调 `active_explorer.run_batch_rename(items, close_on_done, cx)`（explorer_ops.rs，仿 `commit_batch_rename`）。
  - `run_batch_rename` 按 `is_remote(parent)` **拆分**为本地/远程两个 `FileOp::RenameMany`，各自 `run_op`（保留 `JobEnv`/`OpQueue`/`UndoHistory`/`RedoStack`/`OpCenter`）；本地批带 `OpFollowUp { dest: 当前目录, select: 新名列表 }`（与 commit_batch_rename 一致：当前目录内的项选中新名）。
  - 搜索模式完成（`OpOutcome::Done`）后刷新 `search_results` 命中路径/名。
- **收尾**：`ExplorerEvent::BatchRenameFinished { ok, renamed }` → 关闭并聚焦回列表（close=true），或弹窗保留并把 items 更新为新路径/名、清手动编辑、重算预览（应用按钮）；失败时弹窗保留并显示横幅。

## 6. 失败、异步与边界

- **部分失败**：阶段中止 + 已完成项列表；undo 只记已完成（§2.1）；弹窗保留并逐项标注失败原因（`ItemFailure`），已成功项名同步刷新。
- **TOCTOU**：预览后兄弟名变化由执行期错误兜底；不 pre-snapshot 锁目录。
- **混合本地/远程**：拆分执行（§0.8）；「应用」在两子操作都结束后再刷新；统计与冲突校验跨位置照常（冲突按父目录分组，天然隔离）。
- **临时名残留**：成功路径不留临时名；阶段 0 失败尽力回滚；若回滚也失败，错误信息列出残留路径（不上抛静默）。
- **大小写**：所有重名比较走 `to_lowercase()`；纯大小写变更合法且可执行（NTFS `RenameItem` 支持）。
- **远程校验**：Windows 规则保守套用（§0.9）；`: / \ * ? " < > |` 等在远程也被禁止，文档在弹窗提示中可见（错误即反馈）。

## 7. 兼容与权衡

- 无 `settings.json` 结构变更：`menu_order`/`menu_hidden` 对新键宽松（menu_order.rs:231 `stored_orders_load_leniently`）。
- **依赖未提交 WIP**：本设计引用的模态范式 `TabCompareResultDialog`（workspace_tabcompare.rs）当前是未跟踪文件；开工前需该 WIP 落地，或退用 Workspace 既有模态实现（`theme::veil/overlay/elev_3` 独立可用）。在 plan 中作为前置条件记录。
- 远程无撤销是应用级现状而非本任务缺口（§0.7），PRD 已按此收窄。
- `RenameItem` 与 `Entry`（entry.rs:8）字段刻意重复：弹窗引擎不绑定列表加载结构，转换只在 Explorer 边界发生一次。

## 8. 测试与验证（命令见 implement.md）

- core 单测：四模式、regex 捕获/非法、大小写敏感与否、扩展名开关、大小写转换、序号样式与补零/回退、元数据、多行粘贴（整名/行数不足/多余行/CRLF）、dotfile/多扩展名、冲突状态优先级表全用例（含未变更行参与）、互换/链式/纯大小写、父子同选阶段规划、临时名唯一性。
- app 测试：菜单可见性（单/多/背景、文件/文件夹/混合、搜索页）、查找替换→执行→Ctrl+Z→Ctrl+Y、应用驻留、冲突禁用执行、`a↔b` 互换落地、远程/混合拆分（单测层面）、粘贴整名、撤销环形 PutBack。
- 守卫测试：`no_two_items_of_a_menu_share_an_access_key`、`every_letter_of_a_western_language_is_in_its_label`、`every_entry_has_its_row`、`ui_code_uses_theme_tokens`、`ui_text_comes_from_locales`（新测试文件同样被扫描：**字符串字面量不得含 CJK**）。
