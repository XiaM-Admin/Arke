# Quireloft 的 acadrust 集成（调研 2026-12-12）

来源：<https://github.com/Autsunset/Quireloft>（README.zh-CN.md 与 `cad/` 目录，稀疏克隆于临时目录）。

## 事实

- 仓库以 GPL-3.0-or-later 发布；其 CAD crate `quireloft-cad` 依赖 **`acadrust = "=0.6.9"`（`default-features = false`）**，不用 acadrust 自带的 wgpu `render` feature，也不启用 rayon（`parallel` 默认开，被关掉）。
- 解析入口：
  - DWG：`DwgReader::from_stream(Cursor<Vec<u8>>).read()` → `CadDocument`
  - DXF：`DxfReader::from_reader(reader).read()`（自动识别 ASCII/二进制）
- 输出：把文档编译成一条 `Vec<f64>` 命令流（STROKE / FILL / CURVE / TEXT / INSERT），前端 canvas 负责平移缩放绘制；块用索引去重，实例用仿射矩阵。文本单独 intern 成字符串表。
- 编译规则（值得照搬的行为）：
  - 遍历 `doc.model_space_entities()`；块内用 `doc.entities_in_block(name)`。
  - 图层：`common.layer` 为 `"0"` 时继承父图层（块内）；`doc.layers.get(layer)` 查可见性（`is_visible`）与图层色；`common.invisible` 跳过。
  - 颜色：`ByLayer` → 图层色，`ByBlock` → 父颜色，其余用自身；`Color::rgb()` 缺省 `(232,235,239)`；根层用 `Color::Index(7)`。
  - 块引用：`doc.block_records.get(&insert.block_name)`；xref/xref_overlay/external 跳过；`insert.array_points()` 处理 MINSERT 阵列；`insert.get_transform().compose(Transform::from_translation(base * -1.))`；`base` 优先取块定义实体 `EntityType::Block.base_point`。属性（`insert.attributes`）按可见性绘制。
  - 循环保护：祖先栈（`Handle`）判重 + 深度上限 48。
  - 逐实体：Line/Point/Circle(`axes_wcs`,`center_wcs`)/Arc(`point_at_angle_wcs`,`sweep_angle`)/Ellipse(`normal`×`major_axis`×`minor_axis_ratio`,`start/end_parameter`)/Text/Attribute(OCS：`Matrix3::arbitrary_axis(normal)`)/MText(attachment 1-9 → 水平=attach%3、垂直=1+attach/3)/Solid(4 角点，fill)/Face3D(闭合描边)/Insert/Spline/Helix(`flatten()` 成折线，顶点去重)/Block|BlockEnd|Seqend|AttributeDefinition 忽略/其余 `flatten()` 递归。
  - 文本：`parse_plain_text(&t.value).to_plain_text()`、`parse_mtext(&t.value, false).to_plain_text()`；`u` 向量 = 基线×高度×宽度因子，`v` 向量 = 上升方向×高度；对齐枚举映射成锚点编号。
  - 倾斜的 INSERT（矩阵含 Z 分量）把 Z 投影烘焙进块定义（BlockKey 含 projection），实例只保留 2D 线性 + 平移。
  - 失败/跳过计数 `meta.skipped`。

## acadrust 0.6.9 要点

- 纯 Rust；DXF（ASCII/二进制）与 DWG（二进制）R12–R2018+ 读写；约 48 个 `EntityType` 变体；约 40 个代码页自动处理。
- License **MPL-2.0**（文件级 copyleft，与 AGPL-3.0 兼容；Arke 已有 nucleo 先例）。
- features：`parallel`（默认，rayon）、`serde`、`import`、`render`（wgpu）、`export`。我们只需要 `default-features = false`。
- 公开读写器：`DwgReader/DwgWriter/DxfReader/DxfWriter`；`DwgWriter` 可用于测试里生成 DWG 样本（roundtrip）。
- 文档：<https://docs.rs/acadrust/0.6.9>。

## 与本项目的边界

只借鉴行为（实体覆盖、块/图层/颜色规则、上限保护），代码为独立实现；不复制 GPL 源码。
