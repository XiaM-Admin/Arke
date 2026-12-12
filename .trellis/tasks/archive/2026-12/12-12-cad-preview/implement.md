# 实施计划：DWG/DXF CAD 空格预览

> 主会话实现（遵循既有分工：主会话实现 + 质检，质量门前置）。

## 第 1 步：依赖与许可

- [x] 工作区 `Cargo.toml`：`acadrust = { version = "=0.6.9", default-features = false }`
- [x] `crates/core/Cargo.toml`：`acadrust.workspace = true`
- [x] `cargo check -p arke-core`（验证解析/编译通过；同时刷新 Cargo.lock）
- [x] `THIRD_PARTY_NOTICES.md`：新增 acadrust 小节（MPL-2.0、未修改、兼容 AGPL-3.0、来源链接）

## 第 2 步：FileKind 与类型名（core）

- [x] `crates/core/src/filetype.rs`：`FileKind::Cad` + `Cad => ["dwg", "dxf"]`；测试 kinds 清单加 Cad；`wants_type_icon` 注释示例更新
- [x] `crates/core/src/format.rs`：`known_type` 加 dwg/dxf；`KNOWN_EXTENSIONS` 加两项
- [x] `crates/core/locales/core.yml`：`type.dwg`、`type.dxf`（7 语言）
- [x] `crates/core/src/content.rs`：`worth_reading` 的 false 清单加 `FileKind::Cad`（附断言测试）
- [x] 验证：`cargo nextest run -p arke-core`（filetype/format/sort/content/dirsize 全绿；唯一失败为既有 DNS 环境用例）

## 第 3 步：core CAD 模块

- [x] `crates/core/src/cad.rs`：`Drawing`/`Item`/`Extents`/`CadError` + `parse(bytes, ext)`
- [x] 编译遍历（分层规则、颜色、块去重、阵列、属性、xref、循环/深度、预算、拍平、曲线采样、点十字、文本纯化）
- [x] `crates/core/src/lib.rs`：`pub mod cad;`（接口文档齐全，满足 missing_docs）
- [x] 测试：内联 ASCII DXF（LINE + TEXT + INSERT/块 + 图层色 + 隐藏图层）；空模型空间；`DwgWriter` roundtrip（API 不支持则记录并跳过）
- [x] 验证：`cargo nextest run -p arke-core`（640：639 过；`net::tests::unreachable_hosts_are_reported_quickly` 为既有环境失败）

## 第 4 步：app 渲染模块

- [x] `crates/app/src/explorer_cad.rs`：`load_cad` + `drawing_svg`（像素烘焙、共轭矩阵、按色分组路径、白纸/墨色、文本、XML 转义）
- [x] `crates/app/src/explorer_preview.rs`：`#[path = "explorer_cad.rs"] mod cad;`（预览子模块在 preview 内声明）
- [x] 单测（纯函数）：比例/长边 2048、近白→墨色、文本转义与 `text-anchor`、块 `<use>` 矩阵
- [x] 验证：`cargo nextest run -p arke-app cad`（4 个 SVG 单测全绿）

## 第 5 步：接进预览链路（app）

- [x] `explorer_preview.rs`：`load()` 加 `FileKind::Cad => explorer_cad::load_cad(...)`；常量 `CAD_MAX_SOURCE`/`CAD_IMAGE_SIDE`
- [x] `on_stage()` 加 Cad；`load_full_image` 对 dwg/dxf 直接返回
- [x] `preview_details` 与 `look_meta` 不显示 CAD 光栅尺寸
- [x] `app.yml`：`preview.cad_unreadable`（7 语言）
- [x] 测试（`tests_preview_media.rs`）：DXF 预览成图（2048 长边、比例、无尺寸行）、损坏 DXF → Unreadable
- [x] 验证：`cargo nextest run -p arke-app cad`（新增集成用例 `cad_drawings_are_rendered_in_the_preview` 通过，含像素断言）

## 第 6 步：图标与主题

- [x] `crates/app/assets/icons/ft-cad.svg`（16×16 单色：圆环十字准星）
- [x] `crates/app/src/assets.rs`：`FtCad => "ft-cad"`
- [x] `crates/app/src/theme.rs::file_glyph`：Cad → (FtCad, hue 225)
- [x] 验证：clippy 对本功能文件零告警（`cad.rs`/`explorer_cad.rs`）；全 workspace 余量为既有基线

## 第 7 步：变更记录

- [x] `.changeset/<随机名>.md`：minor；英文 + `<!-- zh-TW -->` + `<!-- zh-CN -->`

## 第 8 步：全量质量门与人工验证

- [x] `cargo fmt --all -- --check`
- [x] `cargo lint`（workspace，-D warnings）
- [x] `cargo nextest run --workspace --no-fail-fast`：2786 中 2763 过；4 个失败均为既有环境基线（中文排序规则 ×1、DNS/网络 ×3）；19 个 win_fileops 30s 超时为全量并发负载（单独复跑通过）
- [x] 真实样本渲染：Quireloft 验收样本《阅览桌平面图》DWG/DXF（临时下载，不入库）经 core→SVG→SvgRenderer 出 2048 光栅并人工查看：6 个椅子块实例、多色图层、两行文字正确
- [x] 真实图纸验证：样本 DWG 与 DXF 解析结果一致（18 根图元、1 块、相同边界），2048 光栅清晰可读

## 回滚点

- 第 1 步后：仅依赖与许可，可整体撤下
- 第 3 步后：core 模块独立，未接线
- 第 5 步后：如渲染性能不达标，可先以 `PreviewData::Nothing` 关闭入口再迭代

## 风险与备选

- usvg 处理超大 SVG 慢 → 收紧几何预算或降 `CAD_IMAGE_SIDE`
- 文本排版差异 → 记录为已知近似；必要时改为按宽度因子用 `textLength`
- 极端图纸（密集填充）白忙 → 预算截断已兜底
