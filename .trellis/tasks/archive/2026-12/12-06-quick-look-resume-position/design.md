# Design — Quick Look 记住视频播放位置

## 1. 边界与改动面

| 文件 | 改动 |
| --- | --- |
| `crates/app/src/video_positions.rs`（新） | 存储模块：键规范化、LRU、`init`/`global`/`get`/`record`/`forget`、后台读写、serde 容错、测试 |
| `crates/app/src/explorer_preview.rs` | `sync_video_session` → `autoplay: false`；`Ready` 分支续播（Seek+Play 或 Play）；`stop_video_session` 记录位置 |
| `crates/app/src/main.rs` | 启动时 `VideoPositions::init(default_path(), cx)` |
| `crates/app/src/tests_preview_video.rs` | 4 个 GPUI 测试 |
| `crates/app/src/tests.rs` | FakeShell 若需：`video_opens` 已记 `autoplay`，够用 |
| `.trellis/spec/arke-app/backend/media-hosts.md` | `autoplay` 契约改为 "`Ready` 后由 UI 决定"；新增 `video_positions` 一节 |
| `.changeset/` | `minor` |

不改动：`shell.rs`（`VideoOpenOptions.autoplay` 字段已存在）、`video_host.rs`/`win_video.rs`（host 已支持 `autoplay: false`，只是没人用过——需验证）、`settings.rs`、`search_history.rs`。

## 2. 存储模块 `video_positions.rs`

对齐 `search_history.rs` 的形状（Global entity、后台 load/save、`SAVE_DELAY` 合并、`FILE_VERSION`、`replace_file` 原子替换、坏文件 warn 后当空、`path=None` 时仅内存）。

### 2.1 数据
```rust
/// One video's last stopping point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Stored {
    /// Unix seconds of the last write; the oldest go first when the table is full.
    last: u64,
    position_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct StoredFile {
    version: u32,
    /// Key: the path, lower-cased, see [`key`].
    positions: BTreeMap<String, Stored>,
}
```
`BTreeMap` 让文件输出稳定（便于 diff/测试），键已是小写字符串。

### 2.2 键
```rust
/// The key a video is remembered under: its absolute path, case-folded (Windows paths are
/// case-insensitive), with separators as they are. A renamed or moved file is a new video.
pub(crate) fn key(path: &Path) -> Option<String> {
    if !path.is_absolute() || arke_core::remote::is_remote(path) { return None; }
    Some(path.to_string_lossy().to_lowercase())
}
```
不复用 `search_history::recordable`（它私有的判定相同，但语义是"值得记进搜索历史"）；两处各自表达意图，避免跨模块耦合。`to_string_lossy` 对非 UTF-16 合法路径退化但不 panic（与 `search_history` 存 `PathBuf` 相比这里存 `String`，键需要稳定序列化）。

### 2.3 API
```rust
pub(crate) struct VideoPositions { file: StoredFile, loaded: bool, path: Option<PathBuf>, writer: .., save_task: Option<Task<()>> }
impl VideoPositions {
    pub(crate) fn init(path: Option<PathBuf>, cx: &mut App) -> Entity<Self>;   // 同 search_history
    pub(crate) fn global(cx: &mut App) -> Entity<Self>;
    /// Where to resume `path`, if it was left somewhere worth going back to.
    pub(crate) fn resume_at(path: &Path, cx: &App) -> Option<u64>;
    /// Remembers (or forgets) where `path` stopped, given how long it is.
    pub(crate) fn record(path: &Path, position_ms: u64, duration_ms: Option<u64>, ended: bool, cx: &mut App);
}
```

`record` 规则（PRD R1）：
```
let Some(key) = key(path) else { return };
// Not worth going back to: barely started, or finished.
let finished = ended || duration_ms.is_some_and(|d| position_ms >= d * 95 / 100);
if position_ms < RESUME_MIN_MS || finished { positions.remove(&key) } else { insert(key, Stored{last: now(), position_ms}) }
if len > MAX_ITEMS { drop oldest by `last` until len == MAX_ITEMS }
schedule_save()
```
`RESUME_MIN_MS = 3_000`，`MAX_ITEMS = 500`，`SAVE_DELAY = 2s`，`FILE_VERSION = 1`。

### 2.4 读写的时序保证
- `loaded == false` 时 `record` 只改内存、`send_to_writer` 直接返回（与 `search_history` 相同）：避免启动时文件还没读完就被本次会话的记录覆盖掉。
- `resume_at` 在 `loaded == false` 时返回 `None`（不知道就是从头）——启动后立刻打开视频的极小概率场景下不续播，可接受；`load` 在后台线程、通常 < 50 ms。

## 3. Explorer 集成（`explorer_preview.rs`）

### 3.1 打开：`autoplay: false`
```rust
let options = VideoOpenOptions { max_w, max_h, autoplay: false, volume, muted };
```
host 侧：`run()` 里 `if autoplay { player.command(Command::Play) }`（`video_host.rs:652`）——`false` 时不 Play，主循环照常 `pump`。`Ready` 由 `fill_metadata` 发出，它由 Media Foundation 的 `LOADEDMETADATA`/`DURATIONCHANGE` 事件驱动（`win_video.rs:260`），这两个事件在 `Load()` 解析元数据时触发，与 `Play()` 无关；fake `Player::pump` 也无条件先发 `Ready`。已确认：`autoplay: false` 下 `Ready` 照常到达。

### 3.2 `Ready` 分支：决定起点
```rust
VideoEvent::Ready(meta) => {
    if let Some(view) = self.video_view(&path) {
        view.meta = Some(meta);
        // Start where it was left, if that's worth going back to; the player was opened without
        // autoplay so nothing has played yet.
        let resume = crate::video_positions::VideoPositions::resume_at(&path, cx)
            .filter(|p| *p < meta.duration_ms.saturating_sub(RESUME_MIN_MS));  // 再按真实时长 clamp 一次
        let commands: &[VideoCommand] = match resume {
            Some(p) => { view.position_ms = p; &[VideoCommand::Seek(p), VideoCommand::Play] }
            None => &[VideoCommand::Play],
        };
        if let Some(player) = self.video_player() { for c in commands { player.control(*c) } }
        if view.state == VideoUiState::Starting { view.state = VideoUiState::Playing }
    }
}
```
- `resume_at` 的 `cx: &App`：`handle_video_event` 的 `cx: &mut Context<Self>` 可 `&*cx` 得 `&App`。
- 双重 clamp：存储里的位置可能来自同一文件被替换/截断的旧记录；`Ready` 时的真实 `duration_ms` 是最终权威。
- `view.position_ms = p` 让控制条立刻显示 `03:05`，不等第一个 `State`（250 ms 后）。

### 3.3 停止：记录
> **实现偏差（已修）**：设计原把 `record` 放在 `stop_video_session` 里读 `self.preview`。实现后发现 `set_preview` **第一行就是 `self.preview.take()`**，之后才到 `sync_video_session` → `stop`：那时旧条目的 `VideoView` 已经没了，↓ 切条目时读不到位置（`stepping_away_records_the_position` 测试抓到了）。修法：抽出 `remember_video_stop()`，在 `set_preview` 顶部（preview 还在时）和 `stop_video_session` 里（关闭/出错的路径）都调；并以 **`video_session.path`** 为准而非屏幕上的 preview，避免 `set_preview` 末尾的 `sync` → `stop` 第二次调用时把**新**条目的 `Starting`/0 状态当成旧条目记下来（会把新条目的旧记录误删）。两次调用幂等。

```rust
fn stop_video_session(&mut self, cx: &mut Context<Self>) {   // 签名加 cx
    ...
    // Where it stopped, if it got anywhere.
    if let Some(view) = self.current_video_ref()   // 只读借用
        && let Some(path) = self.preview.as_ref().map(|p| p.path.clone())
    {
        let (ended, pos) = (view.state == VideoUiState::Ended, view.position_ms);
        let dur = view.meta.map(|m| m.duration_ms);
        crate::video_positions::VideoPositions::record(&path, pos, dur, ended, cx);
    }
    if let Some(mut session) = self.video_session.take() && let Some(mut player) = session.player.take() { player.close(); }
}
```
- `stop_video_session` 目前无 `cx`，三个调用方（`sync_video_session`、`close_quick_look`、`set_preview`）都有 `cx`，直接传。
- 只在 `self.video_session.is_some()` 时记录——没有会话（面板、未播放）不记录。
- `Ended` 状态下 `view.position_ms` 是 `duration`；`ended=true` 走"看完→删除"分支。
- `video_failed` 路径：出错时 `stop` 也会被调（`sync_video_session` 的下一次或 `close`）；出错前的位置照常记录，无害。

### 3.4 `toggle_video_playback` 的 `Ended → Seek(0)+Play` 不变
再看一遍从 0 开始，是用户显式操作；到 `Ended` 后 `stop` 时会删掉记录（位置 ≥ 95%），下次打开也从 0。

## 4. 数据流

```
Space ─► sync_video_session ─► open_video_player({ autoplay: false })
Ready(meta) ─► resume_at(path) ─► Some(p) ─► Seek(p), Play ; view.position_ms = p
                                └► None ───► Play
State every 250ms ─► view.position_ms / state 更新
Esc / ↓ / 切条目 ─► stop_video_session ─► record(path, pos, dur, ended) ─► 内存 + 2s 后写文件
```

## 5. 兼容性与风险

- **`autoplay: false` 对 host 是新用法**：`Command::Open.autoplay` 一直存在但总是 `true`。`run()` 的分支逻辑简单；`fake::Player`（测试替身）`command()` 对 `Open { autoplay }` 目前 `=> {}`，`Play` 走 `Command::Play`，所以 FakeShell 路径不受影响。
- **`Ready` 前 UI 状态**：`view.state == Starting`，控制条显示播放图标——与现在一致（现在 `Ready` 前也在播，只是没人看到）。
- **启动竞态**：文件未读完就打开视频 → 不续播。概率小、代价小（从头播）。记录侧靠 `loaded` 守卫不覆盖文件。
- **文件被替换/截断**：旧记录的 `position_ms` 由 `Ready` 时的 clamp 兜底。
- **回滚**：单 commit revert；`video_positions.json` 留在磁盘无害。

## 6. 测试矩阵

> **实施发现**：`FakeShell::video_commands()` 是按 shell 累积的，第二次打开的 `Ready` 回应会和第一次的 `Play` 混在一起。加了 `FakeShell::clear_video_commands()`（第二次打开前清）和 `video_commands_after_start()`（跳过 `Ready` 的回应 `[Seek?] Play`，用于只关心按键/控制条的旧测试）。

| 层 | 测试 | 断言 |
| --- | --- | --- |
| `video_positions::tests` | `key_folds_case_and_refuses_remote` | `C:\A\B.mp4` == `c:\a\b.mp4`；相对路径/`mtp://` → `None`；UNC → `Some` |
| | `barely_started_and_finished_are_forgotten` | 2 999 ms → 删除；`ended` → 删除；`pos >= 95%` → 删除；`dur=None` 且 `pos ≥ 3 s` → 记录 |
| | `the_oldest_go_first_when_full` | 写 600 条 → 500 条，最早 `last` 的被淘汰 |
| | `file_round_trips_and_survives_bad_input` | round-trip；`not json` → Err；未知字段 `#[serde(default)]` 容错；`version` 不符 → 当空 |
| `tests::preview_video` | `a_video_resumes_where_it_stopped` | State(pos=60 000) → Esc → Space → `Ready` 后 `[Seek(60_000), Play]`，`autoplay == false`，`position_ms == 60 000` |
| | `a_finished_video_starts_over` | `State{ended:true,pos:90_000}` → Esc → Space → `[Play]`；`resume_at` 为 None |
| | `a_barely_started_video_starts_over` | State(pos=2 000) → Esc → Space → `[Play]` |
| | `stepping_away_records_the_position` | State(pos=60 000) → ↓ → 新视频 Ready；第一个视频 `resume_at == Some(60_000)` |
| | `a_video_resumes_after_a_restart` | 新 `VideoPositions::init(Some(同一路径))` 读回同一位置（GPUI 测试里用 temp dir） |

## 7. 规范更新（Phase 3.3）
`media-hosts.md`：
- `VideoOpenOptions.autoplay` 一句改为：Quick Look 以 `autoplay: false` 打开，`Ready` 后由 UI 发 `Seek`（有保存位置）+ `Play`。
- 新增 "Video positions" 小节：`video_positions.rs` 的契约（键、500 LRU、3 s / 95% 规则、不进导出、`loaded` 守卫）。
