# Design — Quick Look 标题文件名单击改名

## 现状与约束

- 重命名业务逻辑全部在 `explorer_ops.rs`：
  - `Renaming` 持有 `name`、`input: Entity<TextInput>`、`batch`、`problem`、`fresh`、`pane`。
  - `start_rename_as(name, fresh, pane, window, cx)` 构造输入框、选择范围、订阅 `Confirm`/`Cancel`/`Changed`、`on_blur` 提交，并选中该条目、滚动到可见。
  - `commit_rename_inner` 负责 trim、空名/同名短路、`commit_problem` 拦截、扩展名确认、`FileOp::Rename` 发送与选中跟随。
- 编辑框渲染有三类位置：列表行与缩略图（`explorer_view.rs`，`rename-box`）、侧边预览栏标题（`explorer_preview.rs::pane_title`，`pane-rename-box`）。同一个 `TextInput` 只能绘制一次，非当前位置必须过滤掉。
- Quick Look 标题 `quick_look_title` 目前是纯文本 + 详情行；卡片高度由 `look_card_for` 按 `theme::h_bar()`（48px）计算，标题栏高度不能因编辑框或错误提示而变。
- Quick Look 打开时列表被遮罩，鼠标点不到行；输入框之外的焦点仍在 `list_focus`（列表按键照常工作）。关闭路径分散在遮罩点击、Close 按钮、底栏 Close 键提示、Open、上/下一项，以及程序化的导航/窗口失活。

## 方案

### 状态：给 `Renaming` 再加一个位置标记

保持 `pane: bool` 不动（侧栏任务尚未验收），新增：

```rust
pub(crate) struct Renaming {
    ...
    /// 输入框画在 Quick Look 的标题栏里，列表行与侧栏都不画（同一个输入只能画一次）。
    pub(crate) look: bool,
}
```

`start_rename_as` 增加 `look: bool` 参数：

- `start_rename` → `(false, false)`
- `start_pane_rename` → `(false, true)`
- 新增 `start_look_rename(name, window, cx)` → `(true, false)`，先判断 `self.quick_look` 与 `search_mode`，不在状态时直接返回。

提交、取消、失焦、扩展名确认、搜索命中更新、撤销全部沿用同一份代码。

### 渲染：列表让位、Quick Look 标题接管

- `render_rows` / `render_tile_rows` 过滤由 `!r.pane` 改为 `!r.pane && !r.look`（注释说明第三处位置）。
- `pane_title` 只认 `r.pane`，不受影响。
- `quick_look_title(name, preview, cx)`：
  - `renaming`：`self.renaming` 为 `Some(r)`、`r.look`、`r.name == preview.entry.name`。
  - 编辑态：名字位置画 `ql-rename-box`（高 `theme::s_24()`、`px(s_4)`、`rounded(r_4)`、`bg(surface)`、`border_1`；有 `problem` 时 `border_color(danger)` 否则 `signal_line`；左/右/中 `on_mouse_down` 停止冒泡；`key_context("RenameBox")`；a11y 标签 "Rename"）。
  - 详情行：有 `problem` 时换成 12px danger 文本（`truncate` + tooltip 全文），否则维持 `look_meta`。标题栏高度保持 48px。
  - 静态名字：可改名时 `IBeam` 光标 + hover `wash` + `on_mouse_down(Left)` → `start_look_rename`（并停止冒泡，避免触发标题的拖动/其他处理）；不可改名时保持纯文本（无光标、无监听）。
  - 可改名判定：`renaming.is_none() && !theater && !self.search_mode && self.view().is_some_and(|v| v.iter().any(|e| e.name == preview.entry.name))`。剧场模式标题是窗口 caption（`WindowControlArea::Drag`），平台吞掉按下事件，因此渲染时禁用点击；全屏/普通卡片可点。

### 交互：Tab 继续在 Quick Look 内

`rename_step` 现在提交后固定 `start_rename(next)`（落回列表行）。改为先记住 `renaming.look`：

- `look` 为真：`start_look_rename(next)`，输入框跟着预览移到下一项；
- 否则维持原行为（侧栏 → 列表行）。

### 交互：关闭/其他动作前取消编辑

新增 `end_look_rename(window, cx) -> bool`：若存在 `look` 编辑框，清掉 `renaming`、把焦点交回 `list_focus`、`cx.notify()`，返回是否处理。调用点：

- 遮罩 `quick-look-veil` 点击：先 `end_look_rename` 再 `close_quick_look`。
- 标题 Close 按钮、底栏 Close 键提示：同上。
- `look_open`（Open 按钮 / Open 键提示）：先 `end_look_rename` 再关闭并打开，避免改名异步未完成时按旧路径打开。
- 上/下一项按钮与键提示（`look_step`）：先 `end_look_rename` 再移动，避免编辑框停在被遮罩的旧项上。
- `look_open` 与 `look_step` 增加 `window: &mut Window` 参数；`look_hint` 由 `&Window` 改为 `&mut Window`（`hint_button` 的 listener 本来就有 `&mut Window`）。

Esc 在编辑框内由 `RenameBox` 的 `RenameCancel` 吃掉 → `cancel_rename` 只取消编辑、不关预览；第二次 Esc 才关闭 Quick Look（既有按键路径）。关闭路径若未经过 `end_look_rename`（程序化导航/窗口失活），导航本身已清 `renaming`；失活时由 `on_blur` 既有逻辑提交或随窗口失焦结束，不额外处理。

### 交互：改名后的列表间隙

`commit_rename_inner` 先把选中名改成新名；watcher 重列之前，`preview_target()` 可能因为光标按名字解析不到而短暂返回 `None`，`sync_preview` 会顺手关闭 Quick Look。为此 `Explorer` 增加 `look_rename_pending: Option<Arc<str>>`：

- 提交 Quick Look 改名（`renaming.look && !moving_on`）时记下新名字；
- `sync_preview` 里若新名字已出现在列表中，且该项仍是唯一选中项，把光标放回该项并清标记（用户已移动则保持用户位置）；
- 目标为空且标记仍在时直接返回：卡片保持原样，等下一次列表；
- 关闭 Quick Look、导航、重新开始 Quick Look 改名时清空。

### 视觉

- 编辑框 24px 高 + 详情行 16px = 40px，落在 48px 标题栏内；不新增第二行，卡片尺寸计算不变。
- 长名由 `TextInput` 横向滚动；问题文本一行截断，tooltip 给全文。

### 影响面

| 文件 | 改动 |
| --- | --- |
| `crates/app/src/explorer.rs` | `look_rename_pending` 字段与初始化、导航时清空 |
| `crates/app/src/explorer_ops.rs` | `Renaming.look`、`start_rename_as` 参数、`start_look_rename`、`rename_step` 记住位置、提交时记 pending |
| `crates/app/src/explorer_view.rs` | 两处 `!r.pane` 过滤加 `&& !r.look` |
| `crates/app/src/explorer_preview.rs` | `quick_look_title` 编辑态 + 点击 + `end_look_rename` + 间隙保持 + 交互收口 |
| `crates/app/src/tests_quick_look_rename.rs`（新增） | UI 测试；`tests.rs` 注册模块 |
| `.changeset/*.md` | 用户可见改动说明 |

### 测试方案

用 `FakeFs` + `FakeShell` 的既有 `setup`：

1. 打开 Quick Look（`down space`），等预览加载完。
2. `cx.debug_bounds("ql-name")` 取名字中心，`simulate_click`。
3. 断言 `v.renaming` 的 `look` 为真；`ql-rename-box` 存在；`rename-box` 不存在（列表行没有第二个框）。
4. `simulate_input("summary")` + `enter`；`wait_until` 列表出现 `summary.jpg`；断言 `FileOp::Rename { path, new_name }`；`ql-name` 文本/预览条目为新名；`renaming` 清空。
5. 坏名 `a|b`：`problem == Some(BadChars)`、仍在编辑、`enter` 不发送；Esc 后静态名字恢复。
6. 搜索模式：进入搜索、打开 Quick Look，点击 `ql-name` 不进编辑。
7. 遮罩点击：编辑态点遮罩 → Quick Look 关闭、`renaming` 为空、焦点回到列表（用后续按键/`is_focused` 断言）。

## 风险与取舍

- **同一个输入绘制两次**：列表过滤必须同时排除 `pane` 与 `look`，否则 GPUI 状态冲突。测试专门断言无 `rename-box`。
- **高度**：错误提示放在详情行而不是框下，避免标题栏/卡片尺寸变化。
- **异步改名与 Open 的竞态**：编辑态点 Open 选择“取消编辑再打开”，不提交未确认的名字，避免按旧路径打开。
- **剧场模式**：标题是 caption 区域，平台吞点击；不做额外支持，普通/全屏可用。
- **未更新 spec**：这是 `Renaming` 的第三个渲染位置；若后续再出现第四处，把“编辑框位置标记”的约定写进 `.trellis/spec/arke-app/backend/quality-guidelines.md`。
