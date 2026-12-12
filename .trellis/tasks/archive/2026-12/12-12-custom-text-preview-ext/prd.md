# 支持自定义后缀按文本预览

## Goal

用户在设置中维护一组自定义文件后缀；预览时（右侧预览窗格与 Quick Look）命中这些后缀的文件按 `.txt` 纯文本方式显示。

## Background / Confirmed Facts

- "是否文本"的唯一判定源是 `arke_core::filetype` 的扩展名表（`crates/core/src/filetype.rs:73-103`，文本在 92-94）；未知扩展名归 `FileKind::Other`，当前无可预览内容。
- 预览主流程 `load()`（`crates/app/src/explorer_preview.rs:1269-1391`）判定顺序：目录 → Office → 压缩包 → `.gz` → `match kind`（文本分支在 1352）；右侧预览窗格与 Quick Look 共用 `load`。
- 同一扩展名表还被图标、类型列、`type:` 搜索、批量重命名等使用，不能改全局表来实现"仅预览按文本"，只改预览入口。
- 设置持久化为 `%APPDATA%\Arke\settings.json`（`serde_json` + `#[serde(default)]`）；新增普通字段在 `Settings` 与 `Default` 各加一处即可，无需迁移（`.trellis/spec/arke-app/backend/settings-json.md`）。
- 设置页 Files 分类已有输入框型先例：终端程序（`TextInput` + 输入即保存，`crates/app/src/workspace_settings.rs:127-128,415-423,762-782`）。
- 预览非响应式：改设置后需显式使已打开的预览失效才会重读（`explorer_preview.rs:1495-1504`）。
- i18n 表为 `crates/app/locales/app.yml`，每个 key 需 7 语言齐全；UI 源码禁裸 CJK（需 `\u{}` 转义）；只允许主题令牌。

## Requirements

- R1: 在设置 → Files 分类新增"自定义文本后缀"设置项：单个 `TextInput`，接受英文/中文逗号、分号或空白分隔的多个后缀，输入即保存（沿用现有 500ms 合并落盘）。
- R2: 匹配规则：
  - 大小写不敏感；
  - 输入允许带前导 `.`（如 `.xyz`）；存储前归一化：trim、去前导 `.`、小写、去重、忽略空项；
  - 仅匹配最后一段后缀（`Entry::extension()` 语义；不支持 `tar.gz` 等多段模式）。
- R3: 命中自定义后缀的文件预览完全按 `.txt` 语义：纯文本渲染，不做 Markdown 渲染，不加语法高亮；按文本解码失败（二进制）显示无法预览。
- R4: 自定义后缀优先于所有内置预览判定：Office、压缩包、`.gz`、图片、视频、PDF、Markdown 均让位。
- R5: 默认值为空，不改变现有行为；持久化并在重启后生效；导出/导入设置自动包含该字段。
- R6: 修改设置后，已打开的预览（预览窗格 / Quick Look）立即按新规则重读，无需重新选中文件。
- R7: 7 个语言包文案齐全（标题 + 描述），设置搜索能索引到该项。

## Acceptance Criteria

- [ ] AC1 默认空列表下，现有预览行为不变，既有测试全绿。
- [ ] AC2 设置输入 `xyz` 后，`a.xyz` 文本文件在预览窗格与 Quick Look 中按纯文本显示；`b.XYZ` 同样命中。
- [ ] AC3 输入 `.logx` 与 `logx` 等价；`logx, logx` 重复项只存一份。
- [ ] AC4 输入 `md` 后，`.md` 文件按纯文本显示（不渲染 Markdown）；输入 `png` 后，二进制 PNG 显示无法预览而非图片。
- [ ] AC5 清空输入后，`a.xyz` 恢复默认（无预览）。
- [ ] AC6 设置修改后，已打开的预览立即更新，无需重新选中文件。
- [ ] AC7 重启后设置仍生效；导出/导入设置包含该字段。
- [ ] AC8 i18n 守卫、主题令牌守卫、设置搜索测试通过；`cargo xtask i18n status` 无缺语言。

## Technical Notes

- 解析/归一化函数放在 `arke_core`（预览与测试共用）；`Settings` 存原始输入 `String`，使用时拆分。
- `load()` 在目录检查之后、Office/压缩包检查之前加入自定义判定；命中时走提取出的纯文本加载路径（`read_head` 64KB + `decode_text` + `TextSource`），`lang = None`，跳过 Markdown 特判。
- 设置快照经 `start_preview` 传入 `load`（仿 `show_hidden`）；`Explorer::on_settings_changed` 比较新旧值，变化时使当前预览失效并重读。
- 设置 UI 仿"终端程序"输入框：`TextInput` + `InputEvent::Changed` 即时 `set()`；描述文案说明分隔符规则。

## Out of Scope

- 按文件名 / 通配符匹配（仅后缀）。
- 自定义编码、语法高亮规则。
- 改变图标、类型列、类型搜索、批量重命名等非预览入口的类型判定。
- `tar.gz` 等多段后缀的模式匹配。

## Open Questions

（无）
