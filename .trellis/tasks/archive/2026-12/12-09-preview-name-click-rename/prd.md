# PRD — 侧边预览栏文件名单击改名

## Goal

侧边预览栏（非 Quick Look）标题里的文件名从静态文本改为可单击进入编辑框：单击后原位出现输入框，可直接改名；提交与校验完全复用列表内联重命名的既有路径（`FileOp::Rename`、扩展名确认、非法名字提示、撤销记录）。

## Background — 已确认的事实

- 侧栏标题由 `explorer_preview.rs` 的 `pane_title` 渲染：kind 图标 + 文件 leaf 名（`pane-name` selector）+ 右侧 quiet 动作按钮；标题只在单选时显示（多选显示摘要，无标题）。
- 列表内联重命名状态是 `explorer_ops.rs` 的 `Renaming { name, input, batch, problem, fresh, .. }`，F2、慢速双击、新建文件夹/文件后的自动改名都走它；编辑框由 `explorer_view.rs` 的 `name_cell` 渲染（`rename-box` selector）。
- `start_rename_as` 已处理：默认只选中主名（`arke_core::path::rename_selection`，文件夹/整名显示时全选）、焦点落到输入框、Enter 提交、Esc 取消、失焦提交、输入中/提交时的名字问题提示（`typing_problem` / `commit_problem`）、扩展名变化确认（`extension_changed` + 设置的 `warn_extension_change`）。
- `commit_rename_inner` 通过 `FileOp::Rename` 发送；重命名后选中跟随新名字，搜索结果的命中名由 `rename_search_hits` 更新。
- 预览面板 `preview_column` 里标题行是 `pane_title`；Quick Look 是另一套卡片头（`quick_look_header`），两者无关。
- 预览项来自 `self.preview`，它可能不在当前列表 `view()` 中（搜索模式、滞留预览、Shelf 等）：这类项不能改名，`start_rename_as` 内部也会因找到不到条目直接返回。

## Requirements

### R1 单击进入编辑

- 单击侧栏标题里的文件名文字（不含图标、不含右侧动作按钮）→ 进入编辑态。
- 编辑态下：该名字位置显示输入框；列表里若存在同名的行，不再渲染行内编辑框（同一 `TextInput` 不能在两处绘制，也避免两个输入框）。
- 输入框内容是该条目的 leaf 名；初始选择范围与 F2 一致：普通文件只选中主名（不含扩展名），文件夹或显示名来自 `desktop.ini` 的条目全选。
- 单击不改变选中项（预览项已是唯一选中项）。
- 名字在编辑态时仍保持原字号（`fs_15`）与行内位置，视觉上不跳位。

### R2 改名提交

- Enter 提交；Esc 取消并恢复静态名字；点击标题以外的地方（失焦）提交——与列表内联重命名一致。
- 名字不合法：留在编辑态，输入框边框转 danger 色并在框下显示原因（文案复用既有 `NameError`）；扩展名变化按设置询问确认。
- 提交后走 `FileOp::Rename`，沿用撤销/重做队列；文件列表与预览随 watcher 更新，重命名后的条目保持选中。

### R3 启用范围

- 只作用于侧边预览栏（`render_preview_pane`），不作用于 Quick Look 卡片标题。
- `search_mode` 下、或预览项不在当前列表 `view()` 中时，名字保持静态文本，点击不进入编辑。
- 文件夹同样可以改名（`FileOp::Rename` 已支持）。

### R4 兼容

- 列表的 F2、慢速双击、新建后的自动改名、多选批量改名行为不变。
- 目录/压缩包预览的内容列表标题、多选摘要不变。
- 编辑框与问题提示不越出侧栏宽度；标题行的动作按钮布局在编辑态下保持可用。

### R5 测试与文档

- 新增 UI 测试：单击 `pane-name` 后出现侧栏编辑框（`pane-rename-box`），且列表行没有第二个 `rename-box`；输入新名回车后发送 `FileOp::Rename`、列表名字更新；非法名字留在编辑态并显示问题；Esc 退出编辑并恢复名字。
- 补一条 `search_mode` 下点击不进入编辑的断言（无编辑框、`renaming` 为空）。
- 用户可见改动提供 `.changeset/*.md`（英文 + zh-TW + zh-CN）。

## Acceptance Criteria

- [ ] 侧栏标题文件名可单击进入编辑框，输入框出现在名字原位，光标在框内。
- [ ] 编辑态下列表行不出现重复输入框；退出编辑后列表行恢复原样。
- [ ] 输入新名 Enter → `FileOp::Rename { path, new_name }` 发送，列表与预览显示新名字，选中跟随。
- [ ] 非法名字（如 `a|b`、结尾点/空格）→ 留在编辑态并显示问题；修正后可提交。
- [ ] 扩展名改变时按既有设置弹出确认（关掉该设置时不弹）。
- [ ] Esc 取消不改名；点击别处（失焦）按既有习惯提交。
- [ ] `search_mode` / 预览项不在列表：单击不进入编辑。
- [ ] F2、慢速双击、批量改名、Quick Look 标题行为不变（既有测试全过）。
- [ ] `cargo test -p arke-app preview` 相关用例、`cargo fmt --check`、改动文件 `cargo clippy` 通过。

## Notes

- 复用 `Renaming` 的提交/校验路径，不新建第二套重命名实现。
- 不新增用户可见文案，问题提示沿用既有 `NameError` 文本。
