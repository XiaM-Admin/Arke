# Implement — Quick Look 标题文件名单击改名

## 顺序清单

1. **ops 层**
   - [x] `Renaming` 增加 `look: bool`（注释：输入框画在 Quick Look 标题栏里）。
   - [x] `start_rename_as` 增加 `look: bool` 参数并写入；`start_rename` 传 `false, false`，`start_pane_rename` 传 `false, true`，`poll_pending_rename` 传 `false, false`。
   - [x] 新增 `pub(super) fn start_look_rename(name, window, cx)`：`quick_look` 未开、`search_mode` 时直接返回；其余走 `start_rename_as(name, false, false, true, window, cx)`。
   - [x] `rename_step` 记住 `renaming.look`；提交成功后 `look` 用 `start_look_rename(next)`，其余维持 `start_rename(next)`。
   - [x] 提交 `.look` 改名时记 `look_rename_pending = Some(new_name)`，让卡片在重列间隙不关闭。

2. **列表与侧栏让位**
   - [x] `explorer_view.rs` 两处 `filter(|r| !r.pane)` 改为 `filter(|r| !r.pane && !r.look)`，注释说明第三处位置。
   - [x] 复查 `pane_title` 只认 `r.pane`，不绘制 Quick Look 编辑框。

3. **Quick Look 标题**
   - [x] `quick_look_title` 增加 `cx` 参数，渲染分支：`self.renaming` 中 `look && name 匹配` 时画编辑框，否则静态名字。
   - [x] 编辑框 `look_rename_box(input, problem)`：`ql-rename-box` selector、24 高、4 padding、圆角、`bg(surface)`、`border_1`（problem → danger）、`key_context("RenameBox")`、三个鼠标键 `stop_propagation`、Rename a11y 标签、`TextInput`。
   - [x] 详情行：`problem.is_some()` 时 danger 文本（`truncate` + tooltip），否则 `look_meta`；标题栏 `h_bar` 不变。
   - [x] 静态名字可改名时：`IBeam`、hover `wash`、`on_mouse_down(Left)` → `start_look_rename` + `stop_propagation`。
   - [x] 可改名判定：`!theater && !self.search_mode && self.view().is_some_and(...)`（剧场标题是窗口 caption，不给点击）。
   - [x] `look_rename_pending`：新名字出现在列表且仍唯一选中时把光标放回；目标为空且有标记时 `sync_preview` 直接返回；关闭/导航/重新改名时清空。

4. **交互收口**
   - [x] 新增 `end_look_rename(window, cx) -> bool`：清 `look` 编辑框、`window.focus(&list_focus)`、`cx.notify()`。
   - [x] 遮罩点击、标题 Close、底栏 Close 键提示：先 `end_look_rename` 再关闭。
   - [x] `look_open`、`look_step` 增加 `window: &mut Window`；调用点（Open 按钮、键提示、上/下一项按钮）先 `end_look_rename`。
   - [x] `look_hint` 改 `&mut Window`（`hint_button` 传 `&mut`）。
   - [x] 标题 Open with / Reveal 先结束编辑再执行原动作。

5. **测试**
   - [x] 新建 `crates/app/src/tests_quick_look_rename.rs`，`tests.rs` 注册 `mod quick_look_rename;`。
   - [x] 用例 1：单击 `ql-name` → `ql-rename-box`、无 `rename-box`；输入 → Enter → `FileOp::Rename`、标题/预览新名、`renaming` 清空。
   - [x] 用例 2：坏字符 → `problem`、仍在编辑、Enter 不发送；Esc 恢复静态名字。
   - [x] 用例 3：`search_mode` 下点击不进编辑（无编辑框、`renaming` 空）。
   - [x] 用例 4：编辑态点击遮罩 → Quick Look 关闭、`renaming` 空、焦点回列表（随后 ↓ 生效）。

6. **验证**
   - [x] `cargo fmt`。
   - [x] `cargo test -p arke-app quick_look_rename`：4/4 通过。
   - [x] `cargo test -p arke-app preview_rename`：3/3 通过。
   - [x] `cargo test -p arke-app quick_look`：29/29 通过。
   - [x] `cargo test -p arke-app preview_video`：74/74 通过（一次整包跑出一个时序相关失败，单跑复过）。
   - [x] `cargo test -p arke-app rename`：62 过 / 1 失败（`win_fileops::tests::undo_puts_moved_renamed_and_recycled_items_back`，Windows 文件操作环境相关，既有基线）。
   - [x] `cargo test -p arke-app preview_info`：7 过 / 2 失败（`wide_preview_pane_keeps_the_name_beside_the_actions`、`a_short_window_keeps_the_details_on_screen`，既有环境基线）。
   - [x] `cargo clippy -p arke-app --all-targets`：改动文件无新增警告（分号警告已清；整包仍因仓库既有 `pdfium.rs` unsafe safety-comment 错误失败，非本任务）。

7. **文档与提交**
   - [x] `.changeset/1796810000-quicklooktitleclicks.md`：`default: minor` + 英文/zh-TW/zh-CN。
   - [x] `git status` 确认只含本任务文件；提交 `feat(explorer): rename from Quick Look's title`。
   - [ ] 任务保持 in_progress，等用户验收后归档并记 journal。

## 回滚点

- 单个 commit 可回滚；不涉及数据迁移、设置格式或第三方依赖。

## 验收命令

```bash
cargo fmt
cargo test -p arke-app quick_look_rename preview_rename quick_look
cargo clippy -p arke-app --all-targets
```
