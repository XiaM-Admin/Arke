# PRD — Quick Look 失焦保留

## Goal

新增一个设置项：空格快速预览（Quick Look）在 Arke 主窗口失去焦点（切换到其他窗口/应用）时**保持打开**，需要用户手动关闭（Esc 或再次空格）。该行为**默认开启**；关闭设置后恢复旧行为——窗口失焦即关闭预览（正在播放的视频等既有例外不变）。

## Background — 已确认的事实

- 空格预览的打开状态是 `explorer_preview.rs` 的 `quick_look`，关闭入口是 `close_quick_look`（内部走 `toggle_quick_look`）。
- 窗口失焦的关闭逻辑在 `explorer.rs` 视图构造时注册的 `cx.observe_window_activation`：`!window.is_window_active()` 且不在播放视频、没有打开字幕选择器时调用 `close_quick_look`。
- 目前该逻辑写死，没有设置开关；视频播放中失焦本就不会关闭。
- 设置项定义在 `crates/app/src/settings.rs`（`Settings`，`#[serde(default)]`），UI 开关在 `crates/app/src/workspace_settings.rs`，文案在 `crates/app/locales/app.yml`（需 en / zh-TW / zh-CN / ja / de / es / pt-BR 七种语言）。
- 预览设置卡片 `preview_card` 已包含"预览窗格"开关与"空格键用的预览程序"输入行，新开关适合放在同一卡片下。

## Requirements

### R1 新设置项

- `Settings` 新增布尔字段 `keep_quick_look_on_blur`，序列化键同名，默认 `true`。
- 旧 `settings.json` 缺该字段时按默认（开启）加载；保存后写出该字段。

### R2 行为

- 开启（默认）：窗口失去激活状态时，Quick Look 保持打开；用户用 Esc / 空格 / 关闭按钮手动关闭。
- 关闭：恢复旧行为，窗口失去激活即关闭 Quick Look（`quick_look_is_playing_video()` 与 `video_subtitle_picker_active()` 的既有例外保持不变）。
- 切换文件夹/标签页等导航路径仍会关闭 Quick Look，不受该设置影响。

### R3 设置界面与文案

- Settings › 预览卡片新增一行开关（标题 + 描述），点击立即生效并写入 settings.json。
- 文案进入 `app.yml` 七种语言，遵守既有 `ui_text_comes_from_locales` 约束。

### R4 测试与发布说明

- `settings.rs` 单测：默认开启、`{}` 加载为开启、显式 `false` 可读取并回写。
- `cargo test -p arke-app settings` 与 locale 测试通过；`cargo fmt --check` 通过。
- 用户可见改动补一条 `.changeset/*.md`（英文 + zh-TW + zh-CN，patch）。

## Acceptance Criteria

- [ ] 默认配置（无设置文件 / 旧设置文件）下，按空格打开预览后切换到其他窗口，预览仍在，返回 Arke 后可直接继续查看。
- [ ] 预览保持打开时，Esc 或空格能正常关闭。
- [ ] 在设置里关闭该开关后，切到其他窗口预览即关闭（与原行为一致）。
- [ ] 视频播放中失焦不关闭的既有行为不因开关关闭而改变。
- [ ] 导航到其他文件夹仍关闭预览。
- [ ] 设置项默认值与读写 round-trip 单测通过；七语言文案齐全。
- [ ] `cargo fmt --check`、相关 `cargo test -p arke-app` 通过。

## Notes

- 轻量任务，PRD-only；不新增迁移（新增字段走 serde 默认即可）。
- 只改窗口失焦这一条路径，不动 Esc/空格、预览窗格、外部预览程序等既有逻辑。
