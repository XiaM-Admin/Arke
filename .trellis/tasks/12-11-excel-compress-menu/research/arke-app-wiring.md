# 菜单 / 对话框 / 任务中心接线研究（arke-app）

> 修正：不是“7 个语言文件”，而是 `app.yml` / `core.yml` 每个 key 下并列 7 个语言字段（en, zh-TW, zh-CN, de, es, pt-BR, ja）。

## 菜单

- `MenuCommand` 枚举：`crates/app/src/explorer_menu.rs:98`（`Compress` :133、`MergePdf` :135）。
- 菜单构建：`make_context_menu` :1712 → `build_menu` :1962；文件选择分支 :2045 起全是普通 `if` 决定 push：
  - 「压缩/MergePdf/新建文件夹」在 `!self.search_mode` 内 :2150；
  - MergePdf 条件 :2161-2179：`!single && 全部 pdf_merge::can_merge_name` → `item(lab_with("merge_pdf", t!("menu.merge_pdf", name=pdf), &pdf), None, C::MergePdf)`。
- 构造器：`item` :600、`item_if(enabled)` :640（仅灰显）、`lab(name,text)` :501（name 必须有 `access.<name>`）、`lab_with(name,text,put_in)` :510、`action` :592、`checked_item` :609。
- 图标：`glyph_for` :237（`Compress => Icon::Zip` :253、`MergePdf => Icon::MergePdf` :254），`decorate` :307。
- 点击分发：`run_menu_command` :2608；先 `context_menu.take()` :2628；`C::Compress => start_compress` :2722、`C::MergePdf => start_merge_pdf` :2723；BatchRename :2725 才 `cx.emit(ExplorerEvent::BatchRename)` 由 Workspace 开模态。
- 偏好登记：`pref_key` :4749-4784（archive :4757、merge_pdf :4758）；`order_slot` :4788；`hide_entries` :4840；`local_only` :4801-4823（服务器路径不显示）。
- `menu_order.rs`：`DEFAULT: [&str;22]` :18-41、`CORE=["open","new"]` :44、`resolve` 未知 key 插到内置位置 :48-68。
- `workspace_menuprefs.rs`：`MenuPref` :43-52、`MENU_PREFS` :55-210（merge_pdf :112-118）、强制测试 `every_entry_has_its_row` :996-1010（`assert_eq!(keys, DEFAULT)`，顺序一致）。
- 助记键测试数据表：`explorer_menu.rs` LOCALES :5204、MENUS :5222、LABELS :5293、访问键唯一性 :5353、字母在标签内 :5391。

## 完整 op 流程（以 MergePdf 为模板）

1. `start_merge_pdf` :3636-3695：
   - `OpCenter::begin(cx, "op.merge_pdf", Some((first_name, sources.len())))` :3653 → `(job, ops)`；
   - `ExtractJob { name, archive: None, kind: ArchiveKind::MergePdf, job, ops, progress: ExtractProgress::default(), claim }` :3659-3668；
   - `queue_archive_job(job, "merge-pdf", move |_shell, progress, ops| { ... AppEvent::MergePdfDone { job, result, name, dest } }, cx)` :3659-3694。
2. `queue_archive_job` :3718-3763：入队 `extract_jobs`（队首外 `ops.queued=true`）；`spawn_thread`（定义 explorer.rs:1353）；`op_queue::enter_archive(tab,&ops)`；进度闭包先 `report(&counters,p)`（:1473，写 OpProgress 原子，字节任务需 `work_in_bytes=true`）再 100ms 节流发 `AppEvent::ExtractProgress`；结束发 work 返回事件。
3. 完成：`handle_merge_done` :3827-3866 → `take_extract_job` :3766 → `OpCenter::finish(cx, id, "op.merge_pdf", &state)` :3841（`outcome()` :1499 映射 cancelled）→ Err `self.error`；cancelled `self.notice`；成功 `finish_new_file` :3862（**原地修改不要用它**）。
4. 事件链：`AppEvent` 定义 explorer.rs:344 起（CompressDone :395、MergePdfDone :401）→ `handle_event` :2497 分发 :2594-2617。
5. 取消：op center 行按钮 `explorer_opcenter.rs:637-654`（`cancel.store(true)` + `op_queue::wake()` :649）；banner `cancel_extract` :4004-4008。
6. banner 绘制：`explorer_view.rs:2399-2437`，`match job.kind` 穷尽 :2409-2422（加变体必改）。
7. `ArchiveKind`：:1428-1432，`verb()` :1434-1443（仅两处 match：此处 + explorer_view:2409）。

## 弹窗参照（选项面板）

项目规范 `.trellis/spec/arke-app/backend/modal-dialogs.md`：以 batch rename 为模板：
- 独立 `Entity` + `EventEmitter`，Workspace 用 `Option<Slot>` 持有；slot 存 `dialog`、`_events(Subscribe)`、`_source(observe_release(source_explorer))`；单例早退；提交中禁止关闭必须与源 tab release 观察成对；焦点只回活动 pane；
- `batch_rename.rs`：事件 :33-46、构造 :97（window.focus :104）、submit :581-598、close_if_idle :603-608、finished :620、Render :1929、panel :2000-2035（Role::Dialog + Esc + stop_propagation + theme::overlay()）、veil :2037-2049、chip :946、text_button :1017、action_button :1044、field_box :930；
- Workspace：字段 :477、slot 定义 :549-572、`open_batch_rename` :1705-1759、`on_explorer_event` :1572、渲染 :3743-3762、测试钩子 :659-662。
- 菜单本身不持有面板：`run_menu_command` 先销毁菜单，再做 `cx.emit(ExplorerEvent::Xxx)`，Workspace 建 Entity 入 slot。
- 备选：Explorer 自持 confirm（explorer_confirm.rs）、独立窗口（properties.rs）、锚定 popup（popup.rs）。选 batch_rename 模式。

## OpCenter

- `begin(cx, verb: &'static str, subject: Option<(String, usize)>) -> (u64, Arc<OpProgress>)` :432-471；`verb` 必须 `op.*`。
- `Job` :97-116、`JobState` :89-95、`detail()` :205-274（queued 特判 :213）、`finish(cx,id,verb,&Result<OpOutcome,E>)` :475-500、`forget` :504、`op_icon` :391-399。
- `OpProgress`：原子字段；`report()` 在 explorer_menu.rs:1473-1478（字节任务先置 `work_in_bytes=true`）。

## 测试

- 注册：`tests.rs:41`（compress）、`:77`（merge_pdf）。
- 工具：`setup` :1508、`setup_workspace` :2460、`wait_until` :1570、`right_click` :6355、`menu_labels` :6380、`run_command` :6384、`finished_jobs` :2203。
- `tests_merge_pdf.rs`：真实 %TEMP% 沙箱 + FakeFs 列表 + watcher 事件；用例：出现/单选不出现/混合不出现/产物/选中重命名/重名编号/跳过坏项/全失败报错（:113-153 等）。
- `tests_compress.rs`：菜单命令→后台落盘；取消/失败注入 `compress_done_for_test`（explorer_menu.rs:3992-4001）；`wait_until(|v| v.extract_jobs.is_empty())`。
- 弹窗交互仿 `tests_archive_password.rs`（sandbox_with_secret :13-24、dialog slot :44-51、test hook :71-78）。

## 本地化硬门禁

- `app.yml`：menu.compress :6849、toast.compressing :6857、compress.* :6865-6897、menu.merge_pdf :6905、menupref.merge_pdf :6913、merge.* :6929-6969、op.merge_pdf :6977、access.* :11002 起。
- `core.yml`：pdf.* :596 起、archive.* :442 起。
- `tests.rs:6794-6916 ui_text_comes_from_locales`：源码每个 t!/tn! key 必须 7 语言齐全；`tn!` 需 `_one/_other`；源码字符串字面量禁 CJK（`\u{}` 转义；跳过 tests.rs 与 `#[cfg(test)] mod tests` 之后）。
- 图标：`assets.rs:19-196` `icons!` 宏 `include_bytes!` —— **加变体必须同时放 SVG**，缺文件编译失败；`Icon::Zip` 可零成本复用。`op_center::op_icon` 加分支。

## 易漏点清单

1. ArchiveKind 两处穷尽 match（verb、explorer_view banner）。
2. Icon 变体需 SVG 文件，否则编译失败。
3. `lab()` 的短名需 `access.<name>` 7 语言 + LABELS/MENUS 测试表同步。
4. `MENU_PREFS` 与 `menu_order::DEFAULT` 逐项相等、顺序一致，DEFAULT 长度改 23。
5. 模态必须 observe_release 源 tab（modal-dialogs.md 有历史 bug 记录）。
6. 原地写必须 partial+rename、先落 .bak；失败/取消不留半成品；bak 重名处理用 `path::unique_file_name`（path.rs:407）。
7. 新命令进 `local_only`（服务器路径不显示）。
8. 原地修改**不要** `finish_new_file`（它写撤销=删除并触发重命名），完成后 `self.refresh`。
9. 本地化测试是硬门禁（7 语言、无 CJK 字面量）。
10. 进度：字节任务需 `work_in_bytes = true` 先置。
