# DWG/DXF CAD 空格预览（acadrust）

## Goal

为 Arke 增加 DWG/DXF 图纸的一等公民支持：文件列表里的类型识别/图标/类型名，以及侧栏与空格 Quick Look 的图纸预览（模型空间二维视图，白纸黑线风格，复用现有图片的滚轮缩放/拖动）。解析用纯 Rust 的 `acadrust`（0.6.9，MPL-2.0，DWG/DXF R12–R2018+）。

## 用户已确认的决策

1. 渲染形态：解析后光栅化为图片，复用现有图片缩放/平移；不做矢量画布深缩放。
2. 流程：创建 Trellis 任务，规划评审后实施。

## Requirements

- R1. 文件类型：`dwg`、`dxf` 映射为新的 `FileKind::Cad`（大小写不敏感）。类型列显示本地化名称（Windows 注册名优先，否则内置 “DWG 图形 / DXF 图形”，7 语言）。列表/网格/Quick Look 使用新的内置 CAD 字形图标（蓝色系，风格与现有 ft-* 一致）。
- R2. 预览入口：光标选中或空格 Quick Look 时，与图片一样走 `PreviewData::Image`；侧栏与 Quick Look 都生效。云占位文件不下载；服务器文件允许（整文件读取，受大小上限约束）。
- R3. 解析覆盖（模型空间）：Line、Point、Circle、Arc、Ellipse、Polyline/LwPolyline、Solid（填充）、Face3D、Text、MText、Attribute、Insert（嵌套块、MINSERT 阵列、块属性）、Spline/Helix 拍平；其余实体按 `EntityType::flatten()` 展开。隐藏图层（图层 `is_visible`、实体 `invisible`）跳过；`ByLayer`/`ByBlock` 颜色正确解析；外部参照（xref/xref_overlay/external）与自引用循环跳过（深度上限 48）。
- R4. 呈现：白纸（#FFFFFF）为底；近白实体（含默认色 7）映射为深墨色，保证浅色主题可读；彩色实体保留原色。文本用系统字体排版（含中文回退）。光栅长边 2048 px、保持比例；空格预览中滚轮缩放、拖动、旋转、“实际大小”芯片与图片行为一致。
- R5. 详情行：类型/大小/修改时间照常；不显示光栅像素尺寸（与 SVG 图纸一致），Quick Look 底部信息行同样不显示。
- R6. 上限与失败：源文件 ≤ 64 MiB，0 字节或超限 → 无预览（Nothing）；解析失败 → 本地化原因（Unreadable）；模型空间为空 → Nothing。几何预算（点数/文本数/块数）超出时截断渲染，不报错、不卡死。
- R7. 非预览行为：内容搜索不读取 DWG/DXF（二进制）；搜索类型过滤器不新增 CAD 组（CAD 文件只出现在“全部”下）；图标视图不为 CAD 生成缩略图（用类型图标）；文件操作（复制/删除/拖拽）不受影响。
- R8. 本地化：新增文案键均含 7 语言（en/zh-TW/zh-CN/de/es/pt-BR/ja）；源码无裸 CJK 字面量；颜色只用主题令牌/常量（本功能的自绘白纸与墨色在专属模块中定义）。
- R9. 许可：`acadrust`（MPL-2.0）加入 `THIRD_PARTY_NOTICES.md`（nucleo 先例：说明未修改、与 AGPL-3.0 兼容、来源链接）；许可清单如需再生成则随 `cargo xtask licenses` 刷新。
- R10. 测试：
  - core：内联 ASCII DXF 样本解析（直线/文本/块插入/图层色/隐藏图层）；`DwgWriter` 生成的 DWG roundtrip；空图纸；颜色解析；扩展名映射；`worth_reading` 对 dwg/dxf 为 false；`known_type` 与 `KNOWN_EXTENSIONS` 同步测试通过。
  - app：FakeFs + DXF 样本 → `PreviewBody::Image`（长边 2048、比例正确）；详情无像素尺寸行；解析失败显示 Unreadable；既有测试基线不回归。
- R11. 变更记录：`.changeset/` 新增一条 minor（英文 + zh-TW + zh-CN），描述“预览 DWG/DXF 图纸”。
- R12. 质量门：`cargo fmt` 干净；`cargo lint`（clippy -D warnings）零告警；core/app 测试按仓库工作流全绿（本项目既有环境基线除外）。

## Acceptance Criteria

- [ ] 在含 dwg/dxf 的目录里选中文件，侧栏显示图纸预览；空格打开 Quick Look 同样显示。
- [ ] 预览中可滚轮放大、拖动平移、旋转；“实际大小”为 2048 长边光栅的 100%。
- [ ] 含块（椅/桌重复单元）、中文标注、彩色图层的真实 DWG 与 DXF 均能正确成像，隐藏图层不出现。
- [ ] 损坏/超限文件给出可读提示或无预览，不崩溃、不把二进制内容当文本。
- [ ] 类型列与图标显示 CAD 专属名称与图标；详情不出现“1600 × …”之类光栅尺寸。
- [ ] `cargo lint` 与相关测试通过；changeset 与第三方声明就位。

## Non-Goals（本期不做）

- 矢量画布/深度缩放时的清晰重渲染（后续可在现有 `PreviewBody` 上扩展）。
- 3D 实体/网格着色、布局（paper space）与视口、外部参照加载、图纸编辑。
- 图标视图的 DWG/DXF 缩略图、搜索类型过滤器新增 CAD 组、内容搜索索引图纸文本。
- DWF/DGN 等其它 CAD 格式。
