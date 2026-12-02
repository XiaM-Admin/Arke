# Implementation Plan: Batch File Rename

## 前置条件

- TabCompare 模态范式（`workspace_tabcompare.rs`）为未提交 WIP：确认其已落地，或开工时改用 `theme::veil/overlay/elev_3` 独立实现模态（design §7）。
- 根 `Cargo.toml` 的 `[workspace.dependencies]` 目前**没有** `regex`（`Cargo.lock` 已有该 crate），需要新增一行 `regex = "1"`。

## Ordered Checklist

1. **Core Rule Engine（`crates/core`）**
   - [x] 根 `Cargo.toml` 与 `crates/core/Cargo.toml` 增加 `regex` 依赖。
   - [x] 新建 `crates/core/src/batch_rename.rs` 并在 `crates/core/src/lib.rs` 导出：
     - 类型与枚举按 design §1.1（含 config 级 `case_transform`、`InsertPosition::{Start, At, End}`、`RowStatus`、`RenameStep/RenamePhase`）。
     - 名称拆分与 `path::rename_selection` 对齐（目录、dotfile、`rsplit_once`）。
     - 四种模式的求值（查找替换一律走正则引擎，文本模式 `regex::escape` + `NoExpand`；`At` 按 char 边界钳位；序号样式含双射 26 进制与中文数字回退规则；元数据 jiff 本地时区格式化）。
     - 校验与行状态优先级表（design §1.4，含"未变更行不误报、目标撞未变更行报在变更行"）。
     - `plan_execution`（design §1.5：重叠检测 → 腾挪阶段 → 最终阶段；父子同选按深度降序分批；临时名用 `path::unique_name` 探测；失败中止 + 尽力回滚）。
   - [x] 单测覆盖 design §8 的 core 清单（四模式、regex 捕获/非法、大小写、扩展名开关、序号样式/补零/回退、元数据、粘贴整名/行数边界/CRLF、dotfile/多扩展名、状态优先级全表、互换/链式/纯大小写、父子阶段、临时名唯一性）。

2. **Safe `RenameMany` Execution & Undo（`crates/app`）**
   - [x] `win_fileops.rs`：`RenameMany` 按 `plan_execution` 阶段执行，**每阶段一个独立 `IFileOperation`**；`undo_from` 只接受 `now` 命中"最终路径 → 原始路径"表的改名事件（临时事件不入 undo），`staged` 失败尽力回滚并报告残留。
   - [x] `remote_shell.rs`：`RenameMany` 按相同阶段序列逐条 `remotes.rename`；**不新增远程 undo**（现状，remote_shell.rs:1025–1033）。
   - [x] `win_fileops.rs::undo_with` 的 `PutBack`：按父目录深度升序执行；恢复目标与小写 `now` 成环/链时两阶段临时名；回收站条目天然不参与 staging（design §2.3），`forget_recycled` 不动。
   - [x] `tests.rs` 的 `FakeShell` 实现同阶段协议与 PutBack 加固，供 GPUI 测试使用。
   - [x] `explorer_ops.rs` 新增 `Explorer::run_batch_rename(items, close_on_done, cx)`：按 `is_remote` 拆本地/远程两个 `FileOp::RenameMany` 依次 `run_op`；本地批 `OpFollowUp { dest: 当前目录, select: 新名 }`（仿 `commit_batch_rename`）；搜索模式 `Done` 后刷新 `search_results` 命中。
   - [x] `explorer.rs` 搜索命中路径/名刷新逻辑随之调整。

3. **Multi-select Picker（`shell.rs` / `win_picker.rs`）**
   - [x] `PickRequest` 增加 `target: PickTarget { SingleFile, MultiFiles, Folders }`（`#[serde(default)]` = `SingleFile`）；`Shell::pick_file` 返回类型改为 `Vec<PathBuf>`（取消 = 空），同步 `win.rs`、`remote_shell.rs`（委托）、`FakeShell`、`workspace_settings.rs` 调用点（设置页取首个）。
   - [x] `win_picker.rs`：`MultiFiles` 加 `FOS_ALLOWMULTISELECT` 并枚举 `GetResults`；`Folders` 加 `FOS_PICKFOLDERS | FOS_ALLOWMULTISELECT`；子进程 JSON 协议两侧同改。

4. **Menu、Menu Order、Locales（`crates/app`）**
   - [x] `explorer_menu.rs`：`MenuCommand::BatchRename`；`build_menu` 在 `targets.len() >= 2` 时加行（普通/树形/搜索视图，搜索模式**启用**）；`pref_key` 映射 `"batch_rename"`；`glyph_for` 用 `Icon::Rename`（不新增 SVG）；不进 `local_only`。
   - [x] `menu_order.rs::DEFAULT` 与 `workspace_menuprefs.rs::MENU_PREFS` 在 `"move_new_folder"` 后插入 `"batch_rename"`（两者须等长同序，受 `every_entry_has_its_row` 断言）；开关 id `menu-pref-batch_rename`，note 用新键 `menupref.multi`。
   - [x] `locales/app.yml` 增加 7 语言键：`menu.batch_rename`、`access.batch_rename`、`menupref.multi`、全部 `batch_rename.*`（tab/opt/status/action/notice 命名空间）；更新 `explorer_menu.rs` 测试的 `MENUS`/`LABELS` 覆盖 `batch_rename`。

5. **Batch Rename Modal UI（`crates/app/src/batch_rename.rs` + `workspace.rs`）**
   - [x] `BatchRenameDialog`：4 页签、规则区、`uniform_list` 预览表（状态点、行内错误标签、移除、手动模式行内 `TextInput` + 多行粘贴整名填充、重置）、底栏（添加文件夹/添加文件、重置、排序、统计、应用/执行重命名）。
   - [x] 仅 `theme::*` token 与 `t!(...)`；`Role::Dialog` + Esc 关闭；门禁按 design §4.6（错误/冲突/父目录加载中/submitting 时禁用执行）。
   - [x] `workspace.rs`：`batch_rename: Option<(Entity<BatchRenameDialog>, Subscription)>` 挂载；`ExplorerEvent::BatchRename { items }` → 构造弹窗（`Arc::clone(&services.fs)` 加载 sibling：`fs.read_dir()` 后台线程，结果回填并驱动 pending 门禁）；`Submit`/`Finished` 事件闭环（应用驻留刷新 items/清编辑；执行关闭并聚焦回列表）。

6. **Integration Tests & Quality Verification**
   - [x] 新增 `crates/app/src/tests_batch_rename.rs`（**字符串字面量不得含 CJK**，本地化守卫扫描除精确名 `tests.rs` 外的全部 `src/*.rs`；断言文案走 `t!` 或英文）：
     - 菜单可见性（单/多/背景、文件/文件夹/混合、搜索页）；
     - 查找替换 → 执行 → `Ctrl+Z` → `Ctrl+Y`；
     - 应用驻留 vs 执行关闭；
     - 冲突禁用执行、未变更行不误报；`a↔b` 互换执行；
     - 粘贴整名（含不带扩展名场景）；撤销环形 `PutBack`；
     - 本地/远程拆分单测（`run_batch_rename` 的拆分函数单测即可，不要求远程 GPUI 全链路）。
   - [x] 守卫测试全绿：`no_two_items_of_a_menu_share_an_access_key`、`every_letter_of_a_western_language_is_in_its_label`、`every_entry_has_its_row`、`ui_code_uses_theme_tokens`、`ui_text_comes_from_locales`。

## Validation Commands

- `cargo test -p arke-core batch_rename`
- `cargo test -p arke-app`（本仓 arke-app 只有 bin 目标、**没有 `[lib]`**，`--lib` 会失败；加 `--test-threads=1` 取稳定结果；不要把输出管道给 `tail` 之类的命令，会吞退出码）
- `cargo clippy --workspace --all-targets`
- `cargo fmt --check`

## Status（2026-12-01）

- 切片 1–5 完成并验证：core 38 测试、win_fileops 批改撤销 5 测试、拆分/部分失败单测、弹窗单测 2 个、菜单/守卫测试全绿；`cargo check`、`cargo fmt --check`、`cargo clippy -p arke-app --all-targets` 干净（仅 tests_tabs.rs:3790 用户 WIP 的既有 `too_many_lines` 告警）。
- 切片 D 收尾修正：`batch_part_result` 现与单测语义一致——`Ok(Done)`/`Err(Items|Stopped)` 均把未报失败行计为已重命名；命名函数为 `Explorer::rename_search_hits`。
- 切片 E1/E2 完成：18 个集成测试全绿（含执行中关闭门控、整名粘贴、驻留二轮快照）；全量失败清单经 `--skip "tests::batch_rename"` 实验证明为机器环境/顺序耦合的既有失败，与本任务无关。
- 切片 F 修复（S1–S5、N2）：整名粘贴替换而非插字、驻留后重载 sibling 快照、插入页签缓存字段失步、执行中关闭门控 + 防重开、批改失败不吞（`settle_rename_result`）、部分成功批次也刷新搜索命中。复检发现的 S4 残留风险已补：`BatchRenameSlot` 持有 `cx.observe_release(source)`，源标签页在批改中关闭（报告永不回传）时弹窗随标签一起移除；新测试 `closing_the_source_tab_takes_a_running_dialog_with_it`（变异验证：去掉清槽即失败）。
- 终态验证（2026-12-01）：`cargo fmt --check` 0；`cargo clippy -p arke-app --all-targets` 0（仅 tests_tabs.rs:3790 用户 WIP 既有告警）；`tests::batch_rename` 18 绿、`batch_rename` 22 绿、`rename` 54 绿 + 2 ignored、两个 ui_* 守卫绿、core `batch_rename` 38 绿。

## Risky Files & Rollback Points

- `crates/app/src/win_fileops.rs`（`RenameMany` 阶段化 + `undo_from` 映射 + `undo_with` PutBack staging）：单条 `FileOp::Rename` 路径保持不动；先补/跑通现有 rename 与 recycle 测试再改。
- `crates/app/src/shell.rs`（`PickRequest`/`pick_file` 签名变更波及 `win.rs`、`remote_shell.rs`、`FakeShell`、`workspace_settings.rs`）：变更点集中、可回滚。
- `crates/app/src/explorer_menu.rs` + `locales/app.yml`：每次编辑后立即跑访问键与本地化守卫测试。
- `crates/app/src/batch_rename.rs`：跑 `ui_code_uses_theme_tokens` 防止裸颜色/间距。
- `crates/app/src/tests_batch_rename.rs`：跑 `ui_text_comes_from_locales` 防止测试文件出现 CJK 字面量。
