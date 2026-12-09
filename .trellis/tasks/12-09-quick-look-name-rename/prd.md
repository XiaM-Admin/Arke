# PRD — Quick Look 标题文件名单击改名

## Goal

Quick Look（空格预览）卡片标题栏里的文件名从静态文本改为可单击进入编辑框：单击后原位出现输入框，可直接改名；提交、校验、扩展名确认与文件操作完全复用列表内联重命名的既有路径。

## Background — 已确认的事实

- Quick Look 标题由 `crates/app/src/explorer_preview.rs` 的 `quick_look_header` / `quick_look_title` 渲染：kind 图标 + 文件名（`ql-name` selector）+ 详情行（类型、大小、修改时间等），右侧是 Open / Open with / Show in folder / Close。
- 列表内联重命名状态是 `explorer_ops.rs` 的 `Renaming { name, input, batch, problem, fresh, pane, .. }`；侧边预览栏已在 `pane_title` 里复用这套状态（`pane: bool`，`pane-rename-box`），列表行在 `pane` 态让位（`explorer_view.rs` 过滤 `!r.pane`）。
- `start_rename_as` 已处理：选中该条目、焦点落到输入框、Enter 提交、Esc 取消、失焦提交、输入中/提交时的名字问题提示（`typing_problem` / `commit_problem`）、扩展名变化确认、`FileOp::Rename` 与选中跟随。
- Quick Look 与列表同属一个 `Explorer` 实体；`self.quick_look` 打开时列表被遮罩挡住。Quick Look 打开/关闭时焦点一直在 `list_focus`，只有重命名输入框会临时接管焦点。
- `sync_preview` 以 `preview.path` 判断是否同一项：改名完成后路径变化会重新读取，标题与新名字跟随 watcher 更新。

## Requirements

### R1 单击进入编辑

- 单击 Quick Look 标题里的文件名文字（不含图标、不含右侧按钮）→ 进入编辑态。
- 编辑态下该位置显示输入框（`ql-rename-box`），列表行与侧边预览栏都不再绘制第二个输入框。
- 输入框内容是条目 leaf 名；初始选择范围与 F2 一致：普通文件选中主名（不含扩展名），文件夹或 `desktop.ini` 显示名全选。
- 名字保持原位置与字号层级，不跳位；编辑态下标题栏高度不变。
- 单击不改变选中项（Quick Look 预览项已是当前项）。

### R2 改名提交

- Enter 提交；Esc 取消并恢复静态名字；失焦提交（与列表内联重命名一致）。
- 名字不合法：留在编辑态，输入框边框转 danger 色，原因显示在名字下的详情行（不另加高度）；修正后可提交。
- 扩展名变化按设置询问确认，沿用既有 `ConfirmAction::Op(FileOp::Rename)`。
- 提交后走 `FileOp::Rename`，沿用撤销/重做；列表与 Quick Look 标题、预览随 watcher 更新为新名字，条目保持选中。

### R3 启用范围

- 只作用于 Quick Look 卡片标题；不影响侧边预览栏、列表行、目录/压缩包内容列表。
- `search_mode` 下、或预览项不在当前列表 `view()` 中时，名字保持静态文本且不可点击。
- 文件夹同样可以改名。
- Quick Look 只读文件内容，不写文件。

### R4 Quick Look 其他交互

- 关闭 Quick Look（遮罩点击、Close 按钮 / 键提示、Space/Esc）时取消未提交的编辑，不留下不可见的编辑框；键盘焦点回到列表。
- 标题右侧 Open / Open with / Show in folder 与底栏上一项/下一项被点击时，先取消未提交的编辑再执行原动作，避免改名与打开/切换的竞态。
- Tab / Shift+Tab 在编辑框内提交当前名字并继续编辑列表中的下一项/上一项，编辑框仍在 Quick Look 标题里（预览跟随），不落到被遮罩的列表行里。
- Quick Look 的其余按键（←/→ 翻页、视频/图片旋转提示等）行为不变。

### R5 测试与文档

- 新增 UI 测试：单击 `ql-name` 后出现 `ql-rename-box`，列表行没有 `rename-box`；输入新名回车后发送 `FileOp::Rename`、Quick Look 标题与预览显示新名字。
- 非法名字留在编辑态并显示问题；Esc 退出并恢复静态名字。
- 补 `search_mode` 下点击不进入编辑的断言。
- 用户可见改动提供 `.changeset/*.md`（英文 + zh-TW + zh-CN）。
- 任务文档、changeset 一并提交；任务保持 in_progress 等用户验收。

## Acceptance Criteria

- [ ] Quick Look 标题文件名可单击进入编辑框，输入框在名字原位、光标在框内。
- [ ] 编辑态下列表行/侧栏不出现重复输入框；退出后恢复原样。
- [ ] 输入新名 Enter → `FileOp::Rename { path, new_name }` 发送；标题与预览显示新名字且保持选中。
- [ ] 非法名字（如 `a|b`、结尾点/空格）→ 留在编辑态并在详情行显示原因；修正后可提交。
- [ ] 扩展名改变按既有设置确认；取消确认不改名。
- [ ] Esc 取消；关闭 Quick Look 取消未提交编辑，焦点回列表。
- [ ] `search_mode` / 预览项不在列表：单击不进入编辑。
- [ ] 侧栏改名、F2、慢速双击、批量改名、Quick Look 既有按键与提示行为不变（既有测试全过）。
- [ ] `cargo test -p arke-app quick_look_rename`、相关 `preview_rename` / `quick_look` 用例、`cargo fmt`、改动 `cargo clippy` 通过。

## Notes

- 复用 `Renaming` 的提交/校验路径，不新建第二套重命名实现。
- 不新增用户可见文案；问题提示沿用既有 `NameError` 文本。
