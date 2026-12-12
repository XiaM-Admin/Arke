# 设计：DWG/DXF CAD 空格预览

## 方案总览

```
.cad/.dwg/.dxf ── fs.read（≤64 MiB，后台线程）
      │
      ▼
arke_core::cad::parse(bytes, ext)          ← acadrust 0.6.9（default-features=false）
      │  输出 Drawing：
      │    version / bounds / blocks / root / skipped / truncated
      ▼
explorer_cad::drawing_svg(&Drawing)        ← 纯字符串，世界坐标 → 像素坐标已烘焙
      │  白纸 + 按颜色分组的 <path> + <text> + <defs>/<use> 块实例
      ▼
gpui::SvgRenderer.parse_svg + render_parsed(ExactSize ≤ 2048 长边)
      │
      ▼
PreviewData::Image → PreviewBody::Image（既有缩放/平移/旋转/芯片全部复用）
```

不引入 acadrust 的 `render`（wgpu）与 `parallel`（rayon）：前者与 GPUI 的渲染栈重复且体积大，后者没必要（预览在自己的后台线程里顺序解析）。

## 依赖

- 工作区 `Cargo.toml` 增加 `acadrust = { version = "=0.6.9", default-features = false }`，`arke-core` 引用。MPL-2.0，与 AGPL-3.0 兼容；`THIRD_PARTY_NOTICES.md` 增加一节（参考 nucleo）。
- 版本锁定 `=0.6.9`（与 Quireloft 相同），避免 0.x 的 API 漂移。

## core：`crates/core/src/cad.rs`（新增，lib.rs 注册 `pub mod cad`）

```rust
pub enum CadError { Read(String), Unsupported(String) }   // Unreadable 文案用

pub struct Extents { pub min: [f64; 2], pub max: [f64; 2] } // 世界坐标
pub struct Drawing {
    pub version: String,          // doc.version.as_str()
    pub bounds: Extents,          // 空模型空间时不产出（parse 返回 Ok 但 items 空 → 上层 None）
    pub blocks: Vec<Vec<Item>>,   // 去重后的块定义（本地坐标）
    pub root: Vec<Item>,          // 模型空间
    pub skipped: usize,
    pub truncated: bool,
}

pub enum Item {
    Path  { points: Vec<[f64;2]>, rgb: [u8;3], fill: bool },
    Text  { origin: [f64;2], u: [f64;2], v: [f64;2], value: String,
            align: u8 /*0 左 1 中 2 右*/, vertical: u8 /*0 基线 1 上 2 中 3 下*/, rgb: [u8;3] },
    Block { id: usize, m: [f64;6] }, // 2D 仿射 [a b c d e f]，世界坐标
}
```

- 曲线在编译期按弦高误差采样成折线：`tol = max(w,h) / 4096`，段数 `ceil(sweep / (2*acos(1 - tol/r)))`，夹在 4..=256；避免 SVG arc 的旋转/大弧标志与 y 翻转交互的坑。
- 遍历与 Quireloft 对齐（研究笔记里的行为清单）：图层继承（`"0"` 用父层）、可见性、ByLayer/ByBlock、块 base_point、MINSERT 阵列、属性、xref 跳过、祖先 Handle 栈 + 深度 48。
- 块去重：键 =（`Handle`, 继承图层名, 解析后颜色, 倾斜投影）。倾斜 INSERT（矩阵行含 z）把 z 投影烘焙进块定义，实例矩阵只取 2D 线性 + 平移；否则直接用 2D 线性 + 平移。定义先编译、后 `finish`，保证嵌套块 id 先于父块。
- 边界：根几何直接累计；块实例用本地 AABB 四角乘实例矩阵累计；文本按 origin + v 累计（近似）。空/退化（宽高为 0）→ 上层按 Nothing。
- 预算（防病态文件）：`MAX_POINTS = 500_000`、`MAX_TEXTS = 20_000`、`MAX_BLOCKS = 1024`、`MAX_DEPTH = 48`；超出置 `truncated` 并停止追加，不报错。
- 颜色：`Color::ByLayer`→图层色；`ByBlock`→父色；其余 `.rgb()`，缺省取默认色 7（255,255,255 的 AutoCAD 语义由 app 侧墨色映射处理）。根调用以 `Color::Index(7)` 起。
- Point 实体：画一个短十字（长度 = 对角线 * 0.003），否则 1 点折线不可见。
- 文本内容：`parse_plain_text` / `parse_mtext(..., false)` 转纯文本；换行/`\P` 合并为空格（与单行画布预览一致）。

## app：`crates/app/src/explorer_cad.rs`（新增，`explorer.rs` 注册 `mod cad;`）

- `pub(super) fn load_cad(fs, renderer, path, size) -> PreviewData`：
  - `size == 0 || size > CAD_MAX_SOURCE (64 MiB)` → `Nothing`；读失败 → `Nothing`；`cad::parse` 失败 → `PreviewData::Unreadable(t!("preview.cad_unreadable", error = …))`；空几何 → `Nothing`。
  - 计算像素尺寸：`Sx = w / max(w,h) * CAD_IMAGE_SIDE`，`Sy` 同理，`CAD_IMAGE_SIDE = 2048`，最小 1；`ExactSize`。
  - `renderer.parse_svg(svg.as_bytes())` → `render_parsed` → `PreviewData::Image { info: None }`（与 `load_svg` 同型）。
- `drawing_svg(&Drawing) -> String`（纯函数，单测目标）：
  - 坐标已烘焙到像素空间：`X = (x-min.x)*Sx`，`Y = (max.y-y)*Sy`（y 翻转在坐标层面完成，不用 group 翻转，避免文字镜像）。
  - 块实例矩阵做共轭：`U = F ∘ M ∘ F⁻¹`（`F` 为世界→像素仿射，写一个 6 元组 `compose` 小工具），`<use href="#b{id}" transform="matrix(…)"/>`；定义 `<defs><g id="b{id}">…</g></defs>`。
  - 描边：同一 RGB 的所有非填充折线合成**一个** `<path>`（多子路径 M…L…），`stroke-width=1`（像素空间），`fill="none"`，`stroke-linejoin="round"`；填充路径按 RGB 各自成组。元素数与颜色数成正比，而非实体数。
  - 近白映射：`min(r,g,b) >= 0xE0` → `#23262B`；白纸 `<rect>` 铺满。其余颜色原样。
  - 文本：`font-size = |v|`（像素），`transform="translate(o) rotate(θ) scale(l/font_size,1)"`（`θ`、`l` 由 u 的像素方向/长度得出），`text-anchor` 由水平对齐映射（start/middle/end），`dominant-baseline` 由垂直对齐映射（hanging/central/text-after-edge/默认），`font-family="Segoe UI"`（fontdb 自动回退 CJK），`fill` 同墨色规则。
  - XML 转义文本；`viewBox="0 0 {w} {h}"`，`width/height` 同值。
- 与既有预览的接线（`explorer_preview.rs`）：
  - `load()`：新增 `FileKind::Cad => load_cad(fs, svg, path, size)`；
  - `on_stage()` 加入 `FileKind::Cad`（加载占位与 Quick Look 脉冲框）；
  - `load_full_image()`：`path` 扩展名为 dwg/dxf 时直接返回（原文件不是图片）；
  - `preview_details()` 的尺寸行与 `look_meta()` 的 Image 分支：`FileKind::Cad` 不显示光栅尺寸；
  - `media_placeholder` 用的 `kind_icon` 自动得到新图标。

## 类型/图标/本地化

- `filetype.rs`：`FileKind::Cad`，扩展名表 `Cad => ["dwg", "dxf"]`；更新测试中的 kinds 清单；`wants_type_icon` 注释里“CAD drawings”的例子改为其它扩展名。
- `format.rs`：`known_type` 增 `"dwg" => "type.dwg"`、`"dxf" => "type.dxf"`；`KNOWN_EXTENSIONS` 增两项（有同步测试）；`core.yml` 增 7 语言键（“DWG 图形”“DXF 图形”）。
- `content.rs`：`worth_reading` 的 false 清单加 `FileKind::Cad`。
- `assets.rs`：新增 `FtCad => "ft-cad"` 与 `assets/icons/ft-cad.svg`（16×16 单色：圆环 + 十字准星，CAD 光标意象）。
- `theme.rs::file_glyph`：`FileKind::Cad => (Icon::FtCad, hue(225.))`（介于 Audio 190 与 Doc 250 之间）。
- `app.yml`：`preview.cad_unreadable: "无法读取图纸：%{error}"`（7 语言）。
- `index_query.rs` 不加 `TypeFilter` 组（CAD 只出现在“全部”），无代码改动。

## 关键取舍与风险

- **清晰度上限**：光栅 2048 长边，“实际大小”即 100%，再放大靠插值。深度清晰可后续给 `PreviewBody` 增加 CAD 场景并按窗口重渲染；本期不做。
- **文本排版**：SVG `<text>` 由 usvg/fontdb 用系统字体转路径，CJK 有回退；宽度因子与对齐按 CAD 语义近似（预览可读即可）。
- **渲染耗时**：几何预算把最坏情况限制在数十万点；2048² RGBA ≈ 16 MiB，后台线程光栅化，结果经既有 generation 机制丢弃过期任务。
- **白纸 vs 深色主题**：与 PDF/Word 预览的白色纸张一致；近白实体映射深墨保证两种主题可读。
- **GPL 边界**：只借鉴 Quireloft 已验证的行为规则，独立实现；不复制其源码。

## 测试

- core：内联最小 ASCII DXF（含 LINE/TEXT/INSERT+块定义/图层颜色/隐藏图层）断言 items/bounds/颜色/块；`DwgWriter` 从同一文档写 DWG 再解析（若 API 允许，见实施步骤）；空模型空间；`worth_reading`、`known_type`/`KNOWN_EXTENSIONS` 同步；`filetype` 映射。
- app：`tests_preview_media.rs` 增用例（FakeFs + DXF）：`PreviewBody::Image` 长边 2048、比例正确、详情无尺寸行；损坏 DXF → `Unreadable`。既有 SVG/图片用例回归。
- 质量门：`cargo fmt`、`cargo lint`、`cargo nextest run --workspace`（或仓库既有命令；`--test-threads=1`，无 `--lib`）。
