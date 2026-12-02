# Slice D brief — 批量重命名弹窗 + 接线（给 trellis-implement）

Active task: .trellis/tasks/12-01-batch-rename
先读 design.md §4/§5/§6 与 prd.md；本文件只补锚点与已定决策。切片 C（picker 多选 + 菜单行 + 排序/偏好 + menu.batch_rename 本地化）已完成，`C::BatchRename => {}` 占位在 explorer_menu.rs run_command 中待替换。

## 1. 新文件 crates/app/src/batch_rename.rs（弹窗组件）

`main.rs` 加 `mod batch_rename;`（按字母序）。弹窗实体 `BatchRenameDialog`，仿 `workspace_tabcompare.rs` 的 `TabCompareResultDialog`（新文件 ~408-600：Root+focus handle、Drop 取消、自绘 veil；打开模式 ~2310-2375）。`Role::Dialog`；`theme::veil()/overlay()/elev_3()`；Esc/× 关闭 → 发 `Closed` 事件。

状态：
- `items: Vec<RenameItem>`（arke_core::batch_rename），显示顺序 `order: Vec<usize>`（下标或 id），`mode: RenameMode`，四种 config，`edits: Edits`，`manual_focus: Option<u64>`（聚焦行 item id），`manual_inputs: HashMap<u64, Entity<TextInput>>`（按 id 缓存，勿每帧新建，否则输入焦点丢失；渲染时懒创建并 subscribe Changed→edits），`siblings: Siblings`，`pending: HashSet<PathBuf>`，`submitting: bool`，`banner: Option<String>`。
- sibling 加载：打开时对 items 的全部 distinct 父目录（用 `arke_core::remote::is_remote` 判断、`self.fs.read_dir` 走 RoutingFs 本地+远程；Dialog 构造参数带 `Arc<dyn Fs>` 与 `Arc<dyn Shell>`（添加文件用））在后台线程加载（仿 workspace_settings.rs:545 browse 的 spawn_thread + 通道模式；或 cx.spawn + background_executor），回填 lowercased 名字集合并从 pending 移除；pending 非空禁用执行按钮。
- 预览每帧由 `preview(&items, &rule, &siblings, &EvalContext{..})` 重算（EvalContext.utc_offset 取本机时区；文件信息元数据用）。`order` 变化时先 `sort_items` 再算。
- 页签/规则区/列表按 design §4.3-§4.5。控件朴素即可：开关复用 `workspace_settings::switch`（pub(crate), :4127）；小的枚举选择用分段按钮或自绘下拉均可；数字字段用 TextInput 解析，非法回退默认。列表用 uniform_list（workspace_tabcompare.rs:1576 同款）：类型图标 | 原名(+相对路径副标签) | 状态点 | 新名（手动模式下为行内 TextInput）| × 移除。错误行以文字标签展示（design §4.6）。
- 手动模式多行粘贴：**TextInput 是单行的，paste() 把 \r\n 换成空格**（text_input.rs:762）。给 TextInput 加可选钩子：`multiline_paste: Option<Box<dyn FnMut(&str, &mut Context<Self>) -> Option<String>>>` + setter；paste() 中若文本含 '\n'/'\r' 且钩子存在：钩子返回 Some(replacement) 则仅以 replacement 替换选中区（并照常 emit Changed），返回 None 走原扁平化。Dialog 给每个手动行输入设置该钩子（捕获 WeakEntity<Self> + item id）：调 core `apply_multiline_paste`（从聚焦行起整名原样替换），随后返回该行粘贴后的名字字符串。core 若未导出分行助手，加一个 `pub fn paste_lines(text: &str) -> Vec<String>`（与 apply_multiline_paste 同规则：按 \r\n|\n|\r、去 \r、忽略末尾空行、多余丢弃）。
- 底栏：添加文件夹/添加文件（`shell.pick_file(PickRequest { target: PickTarget::MultiFiles/Folders, .. })`，切片 C 已改为返回 `Result<Vec<PathBuf>>`；任一行 remote 时禁用+提示；chosen 文件夹用 fs.read_dir 展开直接子项，去重加入），重置规则，排序选择，统计「已选 N · 变更 M · 冲突 K」；次「应用」`close_on_done=false`，主「执行重命名」`close_on_done=true`。门禁：RegexError/InvalidName/冲突/pending/submitting 禁用两按钮。
- 事件：`BatchRenameEvent::Submit { changes: Vec<(PathBuf, String)>, close_on_done: bool }`（changes 只含变更行）与 `BatchRenameEvent::Closed`。public(crate) 方法 `fn finished(&mut self, renamed: Vec<(PathBuf, String)>, failures: Vec<(PathBuf, String)>, close_on_done: bool, cx)`：ok=无 failures；全部成功→若 close_on_done 则发 Closed，否则把 renamed 行 path/name 更新、清该行手动草稿/重算；失败→保留，按失败 path 标注行（文案即传入的 text），banner 拼接失败文案，已成功行（renamed）同步新名。

## 1b. 分两轮派发

- D1：TextInput 多行粘贴钩子 + core `paste_lines` 导出 + `crates/app/src/batch_rename.rs` 弹窗组件全量（含模块注册、locale `batch_rename.*` 键、组件内无 CJK 单测）。此时菜单仍是占位 `C::BatchRename => {}`，事件未接，允许 dead_code 警告。
- D2：ExplorerEvent 两变体 + workspace 挂载/订阅 + explorer_ops `run_batch_rename` + OpFollowUp.batch + 菜单 dispatch 实体化 + 搜索命中刷新，替换占位。验证 cargo check + 定向测试。

## 2. 事件与 workspace 接线

- explorer.rs ExplorerEvent 加：
  - `BatchRename { items: Vec<arke_core::batch_rename::RenameItem> }`
  - `BatchRenameFinished { close_on_done: bool, renamed: Vec<(PathBuf, String)>, failures: Vec<(PathBuf, String)> }`。`ItemFailure` 只 derive Debug（shell.rs:141），不能进该枚举；Explorer 发事件前用 `ItemFailure::text()`（shell.rs:180，已本地化）转成 (path, text)。RenameItem 已 derive Clone/Debug/PartialEq/Eq（core/batch_rename.rs:29），事件可直接携带。
- workspace.rs：
  - 字段仿 :469-471：`batch_rename: Option<(Entity<batch_rename::BatchRenameDialog>, Subscription)>`（初始化 None :941 附近）。
  - render 栈 :3482-3490 附近 `.children(self.batch_rename.as_ref().map(|(d, _)| d.clone()))`。
  - on_explorer_event（:1550，穷尽 match）：`BatchRename { items }` → 用 `cx.new(|cx| BatchRenameDialog::new(items, Arc::clone(&self.services.fs), Arc::clone(&self.services.shell), window, cx))` + `cx.subscribe_in`，订阅到 Submit → 调 `source.update(cx, |e, cx| e.run_batch_rename(changes, close_on_done, cx))`（source: &Entity<Explorer>），弹窗保持（等 Finished）；Closed → slot=None。`BatchRenameFinished {..}` → 槽存在时 `dialog.update(cx, |d, cx| d.finished(renamed, failures, close_on_done, cx))`，弹窗自己决定是否再发 Closed（close_on_done 且全成功），Workspace 只在 Closed 时清 slot——不要在 Finished 臂直接清，避免双路径。
- explorer_menu.rs：替换 `C::BatchRename => {}`（:2674 附近）为真实实现。`run_command` 已带 `targets: Vec<(PathBuf, bool /*is_dir*/)>`（显示顺序、树形相对路径已 join；见 :880/:1586 menu_targets）；search_mode 下 targets 即命中完整路径。构造 RenameItem：id=targets 下标 u64；name=path.file_name；is_dir 取 bool；size/modified/created 从 search hit 的 entry（search_mode 用 selected_hits() 对齐）或当前视图 entry 查（找不到则 0/None）。`cx.emit(ExplorerEvent::BatchRename { items })`。

## 3. explorer_ops.rs：run_batch_rename

`pub(super) fn run_batch_rename(&mut self, changes: Vec<(PathBuf, String)>, close_on_done: bool, cx)`：
- 按 `arke_core::remote::is_remote(path)` 拆本地/远程 → 两个 `FileOp::RenameMany { items }`（win_fileops 切片 B1 已按 plan_execution 执行并给本地 undo；远程 remote_shell 已实现、无 undo——现状）。
- 顺序执行：本地先跑（`run_op`），远程随后；用 `OpFollowUp` 标记 + `Explorer.batch_pending: Option<BatchPending>`（{ remote_op, renamed: Vec<(PathBuf,String)>, failures: Vec<ItemFailure>, close_on_done, whole_items: Vec<(PathBuf,String)> }）串起来。`OpFollowUp` 加 `batch: bool`（Copy；derive Default 兼容；全仓 `OpFollowUp {..}` 字面量大多带 `..default()`，缺字段的编译会指出）。handle_op_finished 的**开头**先 `let batch = follow.batch;`（后面 match 分支会移动 follow.select 等字段），在 IFileOperation 分支末尾、`cx.notify()` 前处理：若 batch：成功项 = 该 op 的 RenameMany items 减失败路径（失败判定：failure.path 与 item.path 大小写不敏感相等或在其内）；累计入 pending；若 pending.remote_op 存在则取其 run_op 继续（follow 仍置 batch），否则用 whole_items 顺序 emit `BatchRenameFinished { close_on_done, renamed, failures(转 text) }`。结果 Err(Items{failed}) / Err(Stopped{failed}) 提取 failures；Cancelled/其他错误 → 该项不算 renamed（failures 可留空，弹窗保留 banner 由 ShellError Display 兜底可选）。
- 若本地失败但仍有远程部分：照旧继续远程子操作（design §5 顺序执行），最后一次性 emit。
- follow 照 commit_batch_rename(:1422)：dest=current_path，select=新名（tree::join 相对路径）；search_mode 下 follow.select 无所谓，另做命中刷新。
- 搜索命中刷新：handle_op_finished 里 op 为 RenameMany 且 `search_mode` 且 Ok(Done) 时，把 hits/relevance 中旧路径（results.root.join(rel)）命中的条目替换为 `SearchHit { rel: 新rel, entry: entry.renamed(新名)（Entry::renamed 见 core/entry.rs:187）, snippet }`，Arc 重建（参考 forget_search_hits :3264 的取/换模式，含 search_relevance 同步与 sync_search_pick）；同时把旧 rel 加进 `search_gone`，让仍在进行的 walk 后续送来的旧名命中被过滤（新名不会再从旧 walk 来）。部分失败暂只刷新 Done（对话框「应用」保留时用户可重试）。
- 本地 undo/redo、op center、announce 由既有 run_op/handle_op_finished 流程自动生效，无需新增 Undo 变体。

## 4. 本地化

`crates/app/locales/app.yml` 7 语言（en、zh-TW、zh-CN、ja、de、es、pt-BR）加 `batch_rename.*` 全套键（标题/页签/规则/选项/位置/序号样式/元数据字段/手动提示/状态点 aria?/按钮/统计/排序/提示横幅/regex 错误）。键必须全部 7 语言都有（ui_text_comes_from_locales 强校验；未用键允许）。代码与新测试字符串禁止 CJK 字面量。头部 `menu.batch_rename`/`access.batch_rename`/`menupref.multi` 由切片 C 负责，不经手。

## 5. 守卫与验证

- `cargo check -p arke-app`；`cargo clippy -p arke-app --all-targets`；`cargo fmt`。
- 守卫单测：`cargo test -p arke-app -- --test-threads=1` 太慢时至少跑 `ui_code_uses_theme_tokens`、`ui_text_comes_from_locales`、`no_two_items_of_a_menu_share_an_access_key`、`every_letter_of_a_western_language_is_in_its_label`、`every_entry_has_its_row`、`stored_orders_load_leniently`。注意 app 无 --lib；管道会吞退出码，直接看输出。
- 样式只用 theme::* token；不要 .gap_2() 类数字间距（guard 禁止），用 theme::s_*()。
- 不改 workspace.rs 里 tab-compare WIP 相关代码；workspace.rs 现有未提交修改是用户 WIP，只做本任务最小增量。

## 6. 不做（留给切片 E）

集成测试文件 tests_batch_rename.rs（菜单可见性、执行→Ctrl+Z/Y、应用驻留、冲突禁用、互换、混合拆分单测、粘贴整名、撤销环形）；但本切片新增公共 API 时顺手在新模块内加少量单测（不含 CJK）。
