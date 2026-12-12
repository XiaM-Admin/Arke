# Design — 侧边预览栏文件名单击改名

## 现状与约束

- 列表内联重命名的全部业务逻辑在 `explorer_ops.rs`：
  - `Renaming` 持有 `name`、`input: Entity<TextInput>`、`batch`、`problem`、`fresh`。
  - `start_rename_as` 构造输入框、选择范围、订阅 `Confirm`/`Cancel`/`Changed`、`on_blur` 提交，并选中该行、滚动到可见。
  - `commit_rename_inner` 负责 trim、空名/同名短路、`commit_problem` 拦截、扩展名确认、`FileOp::Rename` 发送与选中跟随。
- 编辑框渲染有两处：`explorer_view.rs::render_rows`（Details/列表行）与 `render_tile_rows`（缩略图视图），都按 `renaming.name == entry.name` 注入 `name_cell`。
- 侧边预览标题 `explorer_preview.rs::pane_title(preview, cx)` 目前只画名字文本；它是 `&self`，一经渲染不与输入框状态关联。

## 方案

### 状态：给 `Renaming` 加一个位置标记

```rust
pub(crate) struct Renaming {
    pub(crate) name: Arc<str>,
    pub(crate) input: Entity<TextInput>,
    pub(crate) batch: Vec<Arc<str>>,
    pub(crate) problem: Option<NameError>,
    pub(crate) fresh: bool,
    /// 输入框画在侧边预览栏的标题里，而不是列表行内。
    pub(crate) pane: bool,
    _subscriptions: [Subscription; 2],
}
```

`start_rename_as` 增加 `pane: bool` 参数，`start_rename` 传 `false`，新增：

```rust
pub(super) fn start_pane_rename(&mut self, name: Arc<str>, window: &mut Window, cx: &mut Context<Self>) {
    self.start_rename_as(name, false, true, window, cx);
}
```

这样提交、取消、失焦、扩展名确认、搜索命中更新等全部沿用同一份代码，不做第二套实现。

### 渲染：列表让位、侧栏接管

- `render_rows` / `render_tile_rows` 取 `renaming` 时过滤 `!r.pane`，pane 态下列表行渲染普通名字。
- `pane_title` 改为 `&self`，在 `self.renaming` 是 `Some(r)`、`r.pane` 且 `r.name == preview.entry.name` 时，用输入框替换名字文本：
  - 盒子：`pane-rename-box` selector、高 `theme::s_24()`、`px(s_4)`、`rounded(r_4)`、`bg(surface)`、`border_1`；有问题时 `border_color(danger)`，否则 `signal_line`；`on_mouse_down` 左/右/中 `stop_propagation`（与行内框同理）。
  - 水平占满名字原本的位置：`flex_1().min_w_0()`；字体继承标题的 `fs_15`。
  - 问题提示：框下 4 px 处的 12 px danger 文本（不超出侧栏，`whitespace_normal`），文案取 `NameError` 既有文本；不用绝对锚定气泡（侧栏空间足够、避免裁剪/遮挡）。
- 名字文本态：包一层可点击区域，带 `IBeam` 光标与 `wash` hover 背景（提示“可编辑”）；`on_click` 调 `start_pane_rename(preview.entry.name.clone())`。

### 可改名的判定（渲染时）

```rust
let can_rename = !self.search_mode
    && self.view().is_some_and(|v| v.iter().any(|e| e.name == preview.entry.name));
```

不可改名时名字保持纯文本、无 hover/光标、无点击监听（避免“可点但无反应”）。`start_rename_as` 内部对不在 `view()` 的条目已有兜底 return，两层保证一致。

### 交互细节

- 单击用 `on_click`（press + release，无拖动）而非 `on_mouse_down`：侧栏标题不是行选择区域，不需要双击/拖动语义。
- 进入编辑的单击会先让列表失焦；`start_rename_as` 把焦点交给输入框，因此在 `on_click` 里直接调用即可。
- 点击右侧动作按钮：输入框失焦 → 按既有习惯提交（与 Explorer 一致），随后按钮动作照常执行。
- Quick Look 打开时 `render_preview_pane` 返回 `None`，pane 输入框不绘制；`Renaming` 仍在，焦点由输入框持有，空格等按键归输入框（与列表内联重命名的既有拦截一致）。
- 长名/中文名/IME 由 `TextInput` 自身处理（单行、横向滚动）。

### 影响面

| 文件 | 改动 |
| --- | --- |
| `crates/app/src/explorer_ops.rs` | `Renaming.pane`、`start_rename_as` 参数、`start_pane_rename` |
| `crates/app/src/explorer_view.rs` | `render_rows` / `render_tile_rows` 过滤 `pane` |
| `crates/app/src/explorer_preview.rs` | `pane_title` 改 `&self`、编辑框 + 点击 + 可改名判定 |
| `crates/app/src/tests_preview_rename.rs`（新增） | UI 测试；`tests.rs` 注册模块 |
| `.changeset/*.md` | 用户可见改动说明 |

## 测试方案

用 `FakeFs` + `FakeShell` 的既有 `setup`：

1. 打开侧栏预览（`preview_pane = true`、`preview_width`），选中一个文件，`wait_until` 预览加载完成。
2. `cx.debug_bounds("pane-name")` 取名字区域中心，`cx.simulate_click(center, Modifiers::none())`。
3. 断言 `v.renaming.as_ref().is_some_and(|r| r.pane && *r.name == "report.docx")`；`debug_bounds("pane-rename-box")` 存在；`debug_bounds("rename-box")` 不存在（列表行没有第二个框）。
4. `cx.simulate_input("summary")` + `enter`；`wait_until` 列表名字变成 `summary.docx`；断言 `shell.ops()` 收到 `FileOp::Rename`，pane 显示新名字且 `renaming` 清空。
5. 另一用例：坏字符输入 `a|b` 后 `renaming.problem == Some(BadChars)`、`renaming` 仍在、`pane-rename-box` 仍在；`escape` 后恢复静态名字。
6. 搜索模式用例：进入搜索（复用现有测试辅助），预览项存在但点击 `pane-name` 后 `renaming` 为空、无 `pane-rename-box`。

## 风险与取舍

- **列表行过滤**：`pane` 态下若列表渲染时仍绘制输入框，GPUI 会对同一个 `Entity<TextInput>` 绘制两次（状态冲突）。过滤是最小且明确的修法。
- **不在列表的预览项**：仅靠 `start_rename_as` 的 return 会让点击“无反应”；渲染时判定避免误导。
- **不改 Quick Look 标题**：需求限定侧栏；Quick Look 是独立卡片头，改动会引入卡片宽度/按键提示的额外布局风险。
- **未更新 spec**：本次是既有 `Renaming` 模式的一个渲染位置扩展，没有新的跨包约定；若后续再出现第三处编辑框位置，再把“编辑框位置标记”的约定写入 `backend/quality-guidelines.md`。
