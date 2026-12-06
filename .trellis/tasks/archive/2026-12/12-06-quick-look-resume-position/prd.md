# PRD — Quick Look 记住视频播放位置

## Goal

用空格再次打开一个看过的视频时，Quick Look 从上次停下的位置继续播放，而不是每次都从头开始；看完的视频、没看多久的视频照旧从头播。横屏/竖屏、本地/网络盘行为一致。

## Background — 已确认的事实（代码证据）

### 播放时序
- `sync_video_session`（`crates/app/src/explorer_preview.rs:1301`）以 `VideoOpenOptions { autoplay: true, .. }` 打开播放器；host 进程 `run()` 在 `Player::open` 成功后**立刻** `Play`（`video_host.rs` ~`:630`）。
- `VideoEvent::Ready(VideoMeta { duration_ms, .. })` 是第一个事件，`handle_video_event` 的 `Ready` 分支（`:1460`）此时才拿到 `duration_ms`，也才能把保存的位置 clamp 到视频长度内。**`Ready` 到达时视频已经在从头播放**（通常已播过 100–300 ms）。
- `VideoEvent::State { playing, ended, position_ms }` 每 250 ms 一次（`fake::Player` 的 `STATE`；`win_video::Player` 同样常量），`ended` 时 `position_ms == duration`。UI 在 `handle_video_event` 的 `State` 分支更新 `view.position_ms`、`view.state`（`:1468`）。
- `seek_video_to(position_ms)`（`:1618`）clamp 到 `meta.duration_ms` 后发 `VideoCommand::Seek`；`toggle_video_playback` 的 `Ended` 分支发 `Seek(0) + Play`。
- 结束点：`stop_video_session()`（`:1340`）是唯一的会话终止处，被 `sync_video_session`（切条目）、`close_quick_look`、`set_preview`（`None`）调用。此时 `view.position_ms` / `view.state` 仍是最后已知值。

### 已有的持久化先例
- `%APPDATA%\Arke\` 下已有 `settings.json`（设置，进导出/备份）、`search_history.json`、`folder_views.json`、`workspaces.json`（本机状态，**不进**导出/备份）。后三者都走 `crate::paths::roaming_file(name)`，后台线程读写，坏文件只 `log::warn!` 后当空处理，下次保存覆盖。
- `search_history.rs` 的形状：`init(path, cx) -> Entity<Self>` 注册为 `Global`，`record(path, is_dir, cx)` 由各 Explorer 调用，`SAVE_DELAY = 2s` 合并突发写入，`FILE_VERSION` 字段区分格式，`arke_core::fs::replace_file(path, tmp, json)` 原子替换，条数上限 `MAX_ITEMS`。
- `crate::prefs::video_volume` / `video_muted` 是**会话级**（不持久化），spec `media-hosts.md` 明确说明；本需求的"位置"要跨会话，所以不能用 prefs。

### 可用的工具
- `arke_core::remote::is_remote(path)`：区分服务器路径（SFTP/WebDAV/MTP）与本地/网络共享。`playable_video` 已用它排除不可播放的路径。
- `search_history::recordable`：`path.is_absolute() && !is_remote(path)`，可直接复用其判定思想。
- FakeShell（`tests.rs`）记录 `video_commands`，`tests_preview_video.rs` 已有 `arrow_keys_seek_within_the_video` 等测试用 `Seek` 命令断言。

## Requirements

### R1 记录播放位置
- 每个视频按**文件绝对路径（不区分大小写）**为键，记录最近一次停止时的 `position_ms`。
- 记录时机：Quick Look 关闭、切到其他条目、或播放出错/结束导致会话终止时（即 `stop_video_session` 被调用的每个路径）。
- **不记录**的情况（等同未看）：位置 < 3 s（视为从头）；位置 ≥ 时长的 95% 或状态为 `Ended`（视为看完）。此时若该键已有记录，**删除**它。
- 不记录的路径：非绝对路径、服务器路径（`is_remote`）。网络共享（UNC）**记录**（它可播放）。

### R2 续播
- Quick Look 打开视频时，播放器以 **`autoplay: false`** 启动。`Ready` 到达后：有保存位置（且 < 时长的 95%）→ 发 `Seek(saved)` 再 `Play`，并把 `view.position_ms` 置为 `saved`；否则直接 `Play`。
- `Ready` 前不 seek（长度未知，无法 clamp）。
- 续播不弹提示、不做动画（决策 D4）。

### R3 存储
- 独立文件 `%APPDATA%\Arke\video_positions.json`，与 `search_history.json` 同模式：`roaming_file()`、后台线程读写、`FILE_VERSION`、`replace_file` 原子替换、坏文件 warn 后当空。
- **不进** settings 导出/备份（装的是本机路径）。
- 最多 **500** 条，LRU 淘汰（最近写入的保留）；每条记录带最后写入时间用于淘汰。
- 写入合并：`stop_video_session` 后 2 s 内的多次记录合并为一次写入。
- 测试/基准环境 `path = None` 时只在内存中，不触盘。

### R4 其他行为不变
- 横屏/竖屏、本地/网络盘、音频-only 文件：除续播外的播放、控制条、键盘行为不变。
- 面板（非 Quick Look）从不播放，不记录也不续播。
- 播放器启动失败/超时的回退路径不变。
- `toggle_video_playback` 的 `Ended → Seek(0)+Play`（再看一遍）不变，从 0 开始。

### R5 测试与交付
- 单元测试（新模块）：键规范化（大小写、分隔符）；LRU 淘汰到 500；< 3 s 与 ≥ 95% 不记录且清除旧记录；坏文件/未知版本容错；序列化 round-trip。
- GPUI 测试（`tests_preview_video.rs`）：
  - 看过一段（State position=60 000）→ Esc → 再 Space → `Ready` 后收到 `Seek(60_000)` 然后 `Play`（命令顺序），且 `autoplay == false`。
  - 看完（`ended`）→ 再 Space → 直接 `Play`，无 `Seek`；存储里没有该键。
  - 只看了 1 s → 再 Space → 从头。
  - 切条目（↓）也记录。
- 更新 `.trellis/spec/arke-app/backend/media-hosts.md`：`autoplay` 契约改为 "`Ready` 后由 UI 决定 Seek/Play"；新增存储模块说明。
- `.changeset`：`minor`（新功能）。

## Acceptance Criteria

- AC1：对一个 10 分钟视频播到 3:05 后 Esc，再 Space：画面从 3:05 开始，控制条显示 `03:05`；`video_commands` 中 `Seek(185_000)` 在 `Play` 之前。
- AC2：同一视频看完（ended）后 Esc 再 Space：从 0 开始；`video_positions.json` 中没有该键。
- AC3：同一视频只播 2 s 后 Esc 再 Space：从 0 开始。
- AC4：`video_opens[0].1.autoplay == false`。
- AC5：重启 Arke 后（模拟：新实体读同一文件）续播仍生效。
- AC6：文件改名的视频视为新视频，从头播（键是路径）。
- AC7：`cargo test -p arke-app -- video_positions tests::preview_video`、`cargo fmt --check`、`cargo clippy`（本任务触及文件）全绿。

## Key Decisions（用户已确认"按建议"）

- **D1 键 = 文件绝对路径，不区分大小写**。改名/移动后视为新视频；不用内容哈希（要读整个文件）。
- **D2 看完视为未看**：位置 ≥ 时长 95% 或 `Ended` 不记录，并清除已有记录。
- **D3 最多 500 条 LRU**，独立文件 `video_positions.json`，不进导出/备份，与 `search_history.json` 同模式。
- **D4 直接跳到保存位置，不弹提示**；保存位置 < 3 s 视为从头。
- **D5（技术，实施时发现）：`autoplay: false`**。否则 `Ready` 到达时视频已从头播了 100–300 ms，续播会先闪一下开头再跳。

## Out of Scope

- "从 xx:xx 继续？"提示或任何续播 UI。
- 按内容哈希识别改名/移动的视频。
- 外部播放器（"打开方式"）的续播。
- 设置页里的开关（如需，后续任务）。
