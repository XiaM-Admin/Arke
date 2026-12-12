# Arke 预览架构与 CAD 接入点（调研 2026-12-12）

## 现有链路（`crates/app/src/explorer_preview.rs`）

- Space 键进 Quick Look；侧栏与 Quick Look 共用 `Preview`/`PreviewBody`。
- 后台加载：`start_preview`（:1736）→ `load`（:1283，按 `FileKind` 分发；`svg: &gpui::SvgRenderer` 已作为参数传入后台线程）。
- `load_svg`（:1166）是现成范式：读字节（`SVG_MAX_SOURCE = 8 MiB`，:1087）→ `renderer.parse_svg` → `render_parsed`（`SvgSize::Size/ExactSize`，`IMAGE_SIDE = 1600`，:108）→ `PreviewData::Image`。
- GPUI 的 `SvgRenderer`（`third_party/gpui-pre/src/svg_renderer.rs`）基于 usvg + resvg（tiny-skia），文本在 parse 阶段转路径；系统字体库 + 内置 IBM Plex Sans/Lilex + CJK 回退可用，支持任意尺寸光栅化（上限 8192）。
- 图片呈现：`PreviewBody::Image` 已有滚轮缩放/拖动/旋转/“实际大小”芯片；`load_full_image`（:11155 附近）在图片长边 > `IMAGE_SIDE` 时按原文件重新解码——CAD 必须跳过（原文件不是图片）。
- 相关判断点：
  - `on_stage`（:9990）/`media_loading`（:9998）：CAD 要加进去，加载时显示脉冲占位。
  - `preview_details`（:4691，:4706 对 svg 特判不显示像素尺寸）与 `look_meta`（:9280）：CAD 不显示光栅尺寸。
  - `content_size`（:4215）、`scrolls`（:4788）、`preview_body`/`quick_look_body` 对 Image 已通用，无需改动。
- 文件类型：`crates/core/src/filetype.rs` 的 `FileKind`（:12）与 `extension_table!`（:73）；`kind_for_extension`。
- 类型标签：`crates/core/src/format.rs` `type_label`（:65）→ `known_type`（:252，键在 `crates/core/locales/core.yml`，7 语言）+ `KNOWN_EXTENSIONS`（:244，有测试保持与 `known_type` 同步）；Windows 注册名优先（后台查询）。
- 内容搜索：`crates/core/src/content.rs` `worth_reading`（:68）用 `_ => true` 兜底——**CAD 必须显式列入 false**，否则会把二进制图纸当文本读。
- 图标：`crates/app/src/assets.rs` `icons!` 宏（`Ft*` 条目 ~:86-100）嵌入 `assets/icons/*.svg`；`crates/app/src/theme.rs` `file_glyph`（:1447）按 `FileKind` 返回 (Icon, 色相)，是穷尽 match，新增 kind 必须补。
- 模块约定：`explorer.rs` 里 `mod preview;`（:81 附近）声明 `explorer_preview.rs`；新 `explorer_cad.rs` 同样在此注册。
- 测试：`crates/app/src/tests.rs` 挂载 `tests_preview_media.rs` 等（FakeFs + TestAppContext）；SVG 范式在 `tests_preview_media.rs:101`（断言 `PreviewBody::Image` 尺寸、详情无像素尺寸行）。core 侧模块测试内联。

## 已确认的取舍（与用户）

- 渲染形态：**光栅图 + 现有缩放**（不是矢量画布深缩放）。
- 任务：创建 Trellis 任务并规划后实施。

## 尺寸/上限参考

- `MAX_THUMBNAIL_SOURCE = 64 MiB`（`filetype.rs:157`）。
- usvg 光栅化单边上限 8192；预览拟用 `CAD_IMAGE_SIDE = 2048`。
- SVG 标签上限参考：`SVG_MAX_TAGS = 150_000`（:1092 附近），生成 SVG 需自带几何预算。
