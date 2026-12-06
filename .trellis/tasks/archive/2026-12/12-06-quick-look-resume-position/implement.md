# Implement — Quick Look 记住视频播放位置

顺序：存储模块（独立可测）→ Explorer 集成（打开/Ready/停止三点）→ 端到端测试 → 交付。每步末尾的命令通过再进下一步。

## 0. 前置

- [ ] `python ./.trellis/scripts/task.py start` 已执行。
- [ ] 读 `.trellis/spec/arke-app/backend/media-hosts.md`（本任务会改它的 `autoplay` 契约）、`settings-json.md`（文件读写的既有约定）。
- [ ] 基线：`cargo test -p arke-app -- --test-threads=1 video_host:: tests::preview_video::` 全绿（预期 30 passed / 1 ignored）。

## 1. 存储模块 `crates/app/src/video_positions.rs`（新文件）

对照 `search_history.rs` 逐段写（Global entity / 后台 load / `schedule_save` 2 s / 单写入线程按序 / `replace_file` / `loaded` 守卫 / `path=None` 仅内存）。

- [ ] `main.rs` 的 `mod` 列表加 `mod video_positions;`（按字母序）。
- [ ] 常量：`SAVE_DELAY = 2s`、`FILE_VERSION = 1`、`MAX_ITEMS = 500`、`RESUME_MIN_MS = 3_000`。`RESUME_MIN_MS` 需 `pub(crate)`（`explorer_preview.rs` 的 `Ready` 分支用它做二次 clamp）。
- [ ] `Stored { last: u64, position_ms: u64 }`、`StoredFile { version: u32, positions: BTreeMap<String, Stored> }`，`StoredFile` 的 `positions` 加 `#[serde(default)]`（容旧文件）。
- [ ] `pub(crate) fn key(path) -> Option<String>`：绝对路径、非 `is_remote`、`to_string_lossy().to_lowercase()`。
- [ ] `VideoPositions { file, loaded, path, writer: Option<flume::Sender<StoredFile>>, save_task }`；`init` / `global` 照 `search_history`。
- [ ] `resume_at(path, cx: &App) -> Option<u64>`：`loaded` 否则 `None`；`key` → `file.positions.get(..).map(position_ms)`。
- [ ] `record(path, position_ms, duration_ms: Option<u64>, ended: bool, cx: &mut App)`：规则见 design §2.3；LRU 淘汰按 `last` 升序丢到 `MAX_ITEMS`；`schedule_save`。
- [ ] `default_path()` = `paths::roaming_file("video_positions.json")`。
- [ ] 单元测试（`mod tests`，文件底部）：
  - `key_folds_case_and_refuses_remote`
  - `barely_started_and_finished_are_forgotten`（用 `cx` 为 `None` 的内存实体：`init(None, cx)`）
  - `the_oldest_go_first_when_full`（直接操作 `file.positions` 构造 600 条 `last` 递增，再调 `record` 一条，断言 500 条且最早的被淘汰）
  - `file_round_trips_and_survives_bad_input`（`parse` 函数：`not json` Err、缺 `positions` 当空、`version` 不符当空）
- [ ] 验证：`cargo test -p arke-app -- video_positions::`。

**回滚点 A**：此步独立可提交（`feat(preview): remember where each video stopped`），若集成受阻可单独落地（此时无调用方，不生效）。

## 2. Explorer 集成 `explorer_preview.rs`

- [ ] `sync_video_session`：`autoplay: true` → `autoplay: false`。更新该函数的 doc 注释（"opened still; `Ready` decides where to start"）。
- [ ] `handle_video_event` 的 `Ready` 分支：按 design §3.2。`resume_at(&path, cx)`——`cx` 此处是 `&mut Context<Self>`，传 `&*cx`（`Context` deref 到 `App`）。二次 clamp：`p < meta.duration_ms.saturating_sub(RESUME_MIN_MS)`。发 `Seek(p)` + `Play` 或 `Play`。
- [ ] `stop_video_session(&mut self, cx: &mut Context<Self>)`：签名加 `cx`；在 `take()` 会话**之前**读取 `current_video` 的 `state`/`position_ms`/`meta.duration_ms` 和 `preview.path`，调 `record`。只在 `self.video_session.is_some()` 时记录。三个调用方同步传 `cx`。
- [ ] 验证：`cargo test -p arke-app -- --test-threads=1 tests::preview_video::`。**预期现有 `quick_look_starts_a_player_for_the_video` 失败**——它断言 `options.autoplay` 为 true（`:139`）。这是 PRD R2 刻意的契约变更：把断言改为 `!options.autoplay` 并更新注释。

## 3. 启动接线 `main.rs`

- [ ] 在 `search_history::SearchHistory::init(..)`（`:682`）旁加 `video_positions::VideoPositions::init(video_positions::default_path(), cx)`。
- [ ] 验证：`cargo build -p arke-app`。

## 4. GPUI 测试 `tests_preview_video.rs`

- [ ] 4 个测试（design §6）。**无需 setup**：`VideoPositions::global(cx)` 在 global 未注册时自动 `init(None, cx)`（纯内存，同 `search_history.rs:231`），而每个 `#[gpui::test]` 有自己的 `App`，所以每个测试天然拿到一个空的内存实体。读位置用 `VideoPositions::global(cx).read(cx)` 上的 `resume_at`，或模块级 `resume_at(path, cx: &App)`。
- [ ] 断言命令顺序：`shell.video_commands()` 里 `Seek(60_000)` 紧接 `Play`；`Ready` 后 `view.position_ms == 60_000`（`wait_until`）。
- [ ] `a_video_resumes_after_a_restart`：退化为模块单测（`video_positions::tests`）：`save` 到 temp 目录唯一文件名 → 新 `StoredFile` 经 `load` 读回 → `resume` 位置一致。GPUI 层不模拟重启（`TestAppContext` 不便建两个 `App`）。
- [ ] 验证：`cargo test -p arke-app -- --test-threads=1 tests::preview_video:: video_positions::`。

## 5. 全量验证

- [ ] `cargo fmt --all`
- [ ] `cargo clippy --locked -p arke-app --all-targets -- -D warnings 2>&1 | grep -v tests_tabs`（基线上 `tests_tabs.rs:3878` 预存在）
- [ ] `cargo test -p arke-app -- --test-threads=1 video_host:: tests::preview_video:: explorer::preview::zoom_tests tests::quick_look:: video_positions::`
- [ ] 手动：对一个几分钟的视频播到中间 Esc 再 Space，确认从中间开始且控制条时间正确；看完再 Space 从头。

## 6. 交付物（Phase 3）

- [ ] `.changeset`：`cargo xtask change minor "Quick Look resumes a video where you stopped watching it" --zh-TW "..." --zh-CN "..."`
- [ ] `media-hosts.md`：`autoplay` 契约 + "Video positions" 小节（design §7）。
- [ ] Conventional Commit：`feat(preview): Quick Look resumes a video where it stopped`。
- [ ] `task.py archive --skip-branch-validation`（仓库惯例：直接提交 main，无 PR）→ 手动 `chore(task): archive …`。

## 风险文件与回滚点

| 文件 | 风险 | 回滚 |
| --- | --- | --- |
| `video_positions.rs` | 写文件覆盖未读完的文件 | `loaded` 守卫（同 `search_history`）；回滚点 A |
| `explorer_preview.rs` `stop_video_session` 签名 | 3 个调用方漏传 `cx` → 编译错 | 编译器兜底 |
| `autoplay: false` | host 不 Play 后是否仍发 `Ready` | 已从代码确认（design §3.1）；`a_host_plays_a_file` 测试覆盖 host 路径 |
| `quick_look_starts_a_player_for_the_video` | `autoplay` 断言翻转 | 刻意变更，PRD R2 |

## 审查门

- 步骤 1 后：模块单测全绿，再进集成。
- 步骤 2 后：现有 12 个 `preview_video` 测试除 `autoplay` 断言外全部不变通过。
- 步骤 5 全绿后进 Phase 3。
