# Slice E brief — 集成测试（E1 测试文件 / E2 全量验证）

Active task: .trellis/tasks/12-01-batch-rename
前置：D2 已接线（ExplorerEvent::{BatchRename, BatchRenameFinished}、Workspace.batch_rename 槽、Explorer::run_batch_rename、搜索命中刷新）。文件 `crates/app/src/tests_batch_rename.rs` 新建；注册在 `crates/app/src/tests.rs` 顶部清单里，仿既有条目 `#[path = "tests_batch_rename.rs"] mod batch_rename;`（模块名取 `batch_rename` 至 `tests.rs` 的 mod 内；如与 `crate::batch_rename` 引名冲突，用别名如 `mod rename_dialog`，path 属性不变）。**该文件被 ui_text_comes_from_locales 扫描：字符串字面量不得含 CJK（测试也不例外）。**

## 需要的弹窗测试钩子（E1 顺手在 crates/app/src/batch_rename.rs 添加；均 `#[cfg(test)]` pub(crate)，避免非测试构建 dead_code）

- `set_find_rule(&mut self, find: &str, replace: &str, case_sensitive: bool, use_regex: bool, cx)`：写 find_replace.rules = vec![规则] 并 notify（用于测试）。
- `set_manual_edits(&mut self, pairs: &[(u64, String)], cx)`：重置 edits 为给定值并 notify。
- `submit_action(&mut self, close_on_done: bool, cx)`：调用私有 submit()（按钮点击的等价入口）。
- `paste_into_row(&mut self, id: u64, text: &str, cx) -> Option<String>`：调用私有 paste_rows（多行粘贴等价入口）。
- 已有：`preview_rows()`、`display_order()`、`execute_enabled()`、`changes()`、`finished(...)`。
- Workspace 侧测试读取：`#[cfg(test)] pub(crate) fn batch_rename_for_test(&self) -> Option<Entity<BatchRenameDialog>>`（workspace.rs，只读槽位）。

## 与 D2 实现对齐的事实（E1 按此写断言）

- 搜索刷新函数实名是 `Explorer::rename_search_hits`（explorer.rs ~:3308；简报早期笔误为 renamed_search_hits）。
- `batch_part_result`（explorer_ops.rs ~:640）语义：`Ok(Done)` 与 `Err(Items|Stopped partial)` 均把"未报失败的行"算作已重命名；取消或整体性错误算 0。撤销（undo）只记录到达最终名的本地行。
- D1 弹窗已有单元测试：a_taken_name_blocks_the_buttons、siblings_load_before_the_buttons_go_live。

## E1 测试用例（tests_batch_rename.rs；harness 仿 tests_tabs.rs 的 Workspace 构造 + FakeFs/FakeShell/apply_to_fake_fs/wait 辅助）

1. 菜单可见性：单选 1 个文件 → menu_labels 无 batch_rename（用 `run_menu_command` 前置打开菜单的既有测试路径，或直接 build_menu 的 labels 检查，参考 tests.rs:6220 的 run_command/menu_labels helper）；多选 2 文件/2 文件夹/混合 → 有；背景（无选中）→ 无；搜索模式选中 ≥2 命中 → 有（若搜索 harness 成本高，可退化为 Explorer 单元级：构造 search_results 后调用 build_menu 的等价 helper；按可行性取舍并在报告说明）。
2. 查找替换→执行→Ctrl+Z→Ctrl+Y：Workspace+FakeFs，选中 a.txt b.txt，打开弹窗（Explorer::run_menu_command(BatchRename) → Workspace 挂载），`set_find_rule("a","b"...)` 使 a.txt→b.txt 冲突则改用不冲突 token；`submit_action(true)`；等 ops_running==0 且 FakeFs 名字变化；断言弹窗关闭（batch_rename_for_test None）；Ctrl+Z → shell.undone 记录 PutBack 且名为原名；Ctrl+Y → shell.ops 再来一条 RenameMany。
3. 应用驻留：`submit_action(false)`，成功后 `batch_rename_for_test` 仍 Some，弹窗 items 名已更新（用 preview_rows 的 name 或 changes() 为空断言）。
4. 冲突禁用：FakeFs 预置目标名，规则造成冲突 → `execute_enabled()==false`；未变更行不误标（规则对部分行无效时，仅变更行计数）。
5. a↔b 互换：`set_manual_edits([(a,"b.txt"),(b,"a.txt")])`，`submit_action(true)` → FakeFs 两名字互换（apply_to_fake_fs 已按 plan_execution staging）；撤销记录两条 PutBack。
6. 多行粘贴整名：`paste_into_row(first_id, "x.md\ny")`（含无扩展名行）→ preview 目标名恰为 x.md / y（不补扩展名），行数不足只填可用行。
7. 本地/远程拆分：FakeFs 同时放 `C:\...` 与一个 `sftp://` 路径（FakeFs 接受任意 PathBuf；remote 判定走 is_remote），选中 2+2，执行后在 shell.ops() 里看到两个 RenameMany 且本地在前；undo 只记录本地项（remote 无 undo 属现状，可断言 undone 条数为 1 或按 D2 实现事实）。
8. 搜索命中刷新（单元级）：构造 `SearchResults`（core::search）含旧名命中，直接调用 explorer.rs 新增的 renamed_search_hits（或 D2 等价命名）→ hits 的 rel/entry 名更新、search_gone 含旧 rel。
9. 守卫与格式化：新文件 CJK-free；`cargo fmt --check`。

E1 验证（不跑全量）：`cargo test -p arke-app tests_batch_rename -- --test-threads=1`、`cargo test -p arke-app batch_rename -- --test-threads=1`、`cargo test -p arke-app menu -- --test-threads=1`、两个 ui_* 守卫、`cargo check`、`cargo clippy -p arke-app --all-targets`（忽略 tests_tabs.rs 里用户 WIP 的既有 too_many_lines 告警）。

## E2 全量验证（E1 完成后单独派发/主会话执行）

- `cargo test -p arke-core -- --test-threads=1`；`cargo test -p arke-app -- --test-threads=1`（长耗；直接看输出，绝不 | head/tail 掩码退出码）；`cargo clippy --workspace --all-targets 2>&1`；`cargo fmt --check`；守卫全绿（no_two_items_of_a_menu_share_an_access_key、every_letter_of_a_western_language_is_in_its_label、every_entry_has_its_row、stored_orders_load_leniently、ui_*）。
- 失败定位后交 trellis-implement 修复，再 trellis-check 终审。
