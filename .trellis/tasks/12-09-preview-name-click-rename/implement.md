# Implement — 侧边预览栏文件名单击改名

## 顺序清单

1. **ops 层**
   - [x] `Renaming` 增加 `pane: bool`（注释：输入框画在侧边预览栏标题里）。
   - [x] `start_rename_as` 增加 `pane: bool` 参数，构造 `Renaming` 时写入；`start_rename` 传 `false`，新建后的自动改名 `poll_pending_rename` 传 `false`。
   - [x] 新增 `pub(super) fn start_pane_rename(name, window, cx)`，调 `start_rename_as(name, false, true, window, cx)`。
2. **列表让位**
   - [x] `explorer_view.rs::render_rows` 的 `renaming` 过滤 `!r.pane`。
   - [x] `render_tile_rows` 同样过滤。
   - [x] 复查：`renaming.as_ref` 的渲染入口只有 Details 行与 tiles 两处（其余是 `is_some()` 拦截与测试）。
3. **侧栏编辑框**
   - [x] `pane_title` 改 `&self`；pane 态渲染 `pane_rename_box(input, problem)`，否则静态名字。
   - [x] 静态名字：可改名时加 `IBeam` 光标、hover `wash`、`on_mouse_down(Left)` → `start_pane_rename`；不可改名时保持原样（无监听）。
   - [x] `pane_rename_box`：`pane-rename-box` selector、24 高、4 padding、圆角、problem → danger 边框、stop_propagation、`RenameBox` key context、问题文本在框下。
4. **测试**
   - [x] 新建 `crates/app/src/tests_preview_rename.rs`，`tests.rs` 注册 `mod preview_rename;`。
   - [x] 用例 1：单击 pane 名字 → pane 编辑框 + 无重复列表框；输入 → Enter → `FileOp::Rename` 发送、列表更新、pane 跟随新名。
   - [x] 用例 2：坏字符 → 留在编辑态并 `problem`；Esc 取消恢复静态名。
   - [x] 用例 3：搜索结果的预览项点击不进入编辑（窗口加宽到 1600 让搜索列与预览并存）。
5. **验证**
   - [x] `cargo fmt`。
   - [x] `cargo test -p arke-app preview_rename`：3/3 通过。
   - [x] `cargo test -p arke-app rename`：58 过 / 1 失败（`win_fileops::tests::undo_puts_moved_renamed_and_recycled_items_back`，Windows 文件操作环境相关，与本次改动无关）。
   - [x] `cargo test -p arke-app preview_info`：7 过 / 2 失败（`wide_preview_pane_keeps_the_name_beside_the_actions`、`a_short_window_keeps_the_details_on_screen`）；已用 `git stash` 在 HEAD 上复现同样失败，属既有环境问题。
   - [x] `cargo clippy -p arke-app --all-targets`：改动文件无新增警告；仓库既有 `pdfium.rs` 安全注释错误不属于本任务。
6. **文档与提交**
   - [x] `.changeset/1796796003-previewtitleclicksrename.md`：`default: minor` + 英文/zh-TW/zh-CN。
   - [ ] `git status` 确认只含本任务文件；提交 `feat(explorer): rename from the side preview's title`。
   - [ ] 任务保持 in_progress，等用户验收后归档并记 journal。

## 回滚点

- 单个 commit 可回滚；不涉及数据迁移、设置格式或第三方依赖。

## 验收命令

```bash
cargo fmt
cargo test -p arke-app preview_rename preview_info
cargo clippy -p arke-app --all-targets
```
