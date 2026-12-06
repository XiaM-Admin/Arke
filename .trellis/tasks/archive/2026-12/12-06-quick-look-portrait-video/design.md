# Design — Quick Look 竖屏视频适配

## 1. 边界与改动面

| 文件 | 改动 |
| --- | --- |
| `crates/app/src/explorer_preview.rs` | 卡片尺寸按内容比例推导；竖屏 stage 的画面区域与控制条布局；`video_frame_size` 按比例返回 |
| `crates/app/src/video_host.rs` | `fit_size`、`write_frame`、`read_frame` 改为面积约束；`Command::Open` 夹取范围；测试替身 `fake::Player` 的尺寸夹取 |
| `.trellis/spec/arke-app/backend/media-hosts.md` | 共享帧约束：`w × h ≤ 1920 × 1080`（面积）而非各自上限 |
| `crates/app/src/tests_preview_video.rs`、`crates/app/src/video_host.rs`（tests） | 新增竖屏测试 |
| `.changeset/<name>.md` | Fixes 条目（en / zh-TW / zh-CN） |

不改动：`shell.rs`（`VideoOpenOptions` 字段不变）、`win_video.rs`（仍调 `fit_size`，仍按 `self.size` 创建纹理和 `TransferVideoFrame`）、`theme.rs`、`motion.rs`、侧边预览面板。

## 2. 卡片尺寸：从"窗口"到"窗口 + 内容比例"

### 2.1 现状
`render_quick_look` → `look_card(viewport)` → 固定横版；`look_stage(viewport)` 从卡片减栏高。`look_area()`（`self.screen.0`）与 `video_frame_size()`（`self.screen.0` × scale）用同一推导。

### 2.2 设计
引入一个"画面比例"参数 `fit: Option<(u32, u32)>`（视频 `meta.width/height`，`Ready` 前为 `None`）：

```rust
/// Quick Look card for a window, shaped for content of `fit` (width, height) when it is portrait:
/// most of the window's height, the picture's width plus room on both sides, at least wide enough
/// for the controls, never wider than the plain card.
pub(crate) fn look_card_for(viewport: Size<Pixels>, fit: Option<(u32, u32)>) -> Size<Pixels>
pub(crate) fn look_card(viewport: Size<Pixels>) -> Size<Pixels>   // = look_card_for(viewport, None)，保留
```

规则（竖屏 `h > w` 时）：
1. `plain = look_card(viewport)`。
2. `stage_h = plain.height − h_bar − h_ctx − 2px`（现有 `look_stage` 推导）。
3. 画面可用高度 `pic_h = stage_h − video_bar_room()`（给控制条留出底部留白，高度见 §4.2）。
4. `pic_w = pic_h × w / h`；`width = pic_w + 2 × pdf_pad()`；`width = width.max(look_hints_min_w()).min(plain.width)`。
5. 高度不变（`plain.height`）。

横屏/方形/`None` → 原样返回 `look_card(viewport)`，保证 R4。

**`look_hints_min_w()`（640）复用**：它正是"底栏放得下快捷键提示"的宽度，与控制条最小宽度（≈420）兼容，且让竖屏卡片底栏仍显示提示，UX 一致。

### 2.3 调用点
- `render_quick_look`：`let fit = portrait_fit(&preview.body); let size = look_card_for(viewport, fit);`，其余不变（`motion::appear` 的 id 不变 → 不重放入场动画）。
- `look_area()`、`look_stage()`：**不改**。它们只服务图片（`shown_rect`/`zoom_chip`）和 PDF（`look_page_area`），这些内容不是 `Video`，卡片永远是横版。
- `video_frame_size()`：改为返回"stage 长边 × 长边"（见 §2.5）。

```rust
/// (width, height) of the video Quick Look shows, when it is portrait and the player has
/// reported its size; `None` for landscape, square, not-yet-known and non-video bodies.
fn portrait_fit(body: &PreviewBody) -> Option<(u32, u32)>
```
自由函数（不取 `&self`，便于单测）：`PreviewBody::Video(view)` 且 `view.meta` 的 `height > width` 且 `width > 0` → `Some((width, height))`。

### 2.4 时序（D1：无尺寸动画）
1. 空格 → `toggle_quick_look` → `sync_video_session` → `open_video_player`。此时 `meta` 未知，协议里 `Open` 只发一次，`Ready` 后不能重发。
2. `VideoEvent::Ready(meta)` → `handle_video_event` 写 `view.meta` → `cx.notify()` → 下一帧 `render_quick_look` 用 `look_card_for(.., Some(..))` 得竖版卡片。尺寸一步到位。
3. 因此 **`max_w × max_h` 必须在比例未知时就容纳两种摆法**：传"stage 长边 × 长边"的正方形盒子（§2.5）。`fit_size` 永不放大，横屏视频实际仍受 stage 宽度约束，竖屏视频则可用满高度。卡片比例只影响**显示**。

### 2.5 最终 `video_frame_size`
```rust
/// The box frames are fitted inside, in device pixels: the stage's long side on both axes. The
/// video's orientation isn't known when the player starts, and `fit_size` keeps the ratio and
/// never upscales, so a landscape video is still bounded by the stage's width in practice and a
/// portrait one by its height.
fn video_frame_size(&self) -> (u32, u32) {
    let stage = look_stage(self.screen.0);
    let scale = self.screen.1.max(1.);
    let long = (f32::from(stage.width.max(stage.height)) * scale).round().max(1.) as u32;
    (long, long)
}
```
数值：1280×800 @100% → long ≈ 1126 → 横屏 `(1126, 633)`（现状 1126×620，画面在 stage 里仍 `Contain`，无可见差异）；竖屏 1080×1920 → `(633, 1126)`，面积是现状 608×620 的 **1.9 倍**。4K @2x → long ≈ 4400，由 `Command::Open` 夹到 `MAX_SIDE = 1920` → 竖屏帧 `(1080, 1920)` 原样。

现有 `video_host::open` 的 `clamp(1, MAX_W)` / `clamp(1, MAX_H)` 会把高度卡回 1080，所以 `Open` 的夹取改为单边 `MAX_SIDE`（§3.4）。

## 3. 共享帧：面积约束

### 3.1 常量与夹取
```rust
/// Frames are fitted inside this area, keeping their aspect ratio: a 1920 × 1080 landscape frame
/// and a 1080 × 1920 portrait one both fit.
const MAX_AREA: u64 = MAX_W as u64 * MAX_H as u64;   // 2,073,600
const MAX_SIDE: u32 = MAX_W;                          // 1920（最长单边）
```
`SLOT_BYTES` 不变（按 `MAX_W × MAX_H × 4` 分配；面积约束保证 `stride × height ≤ SLOT_BYTES`）。

```rust
/// Whether a frame of this size fits a slot (an area limit, so either orientation is fine).
const fn fits(width: u32, height: u32) -> bool {
    width >= 2 && height >= 2 && width <= MAX_SIDE && height <= MAX_SIDE
        && width as u64 * height as u64 <= MAX_AREA
}
```

### 3.2 `fit_size`
```rust
pub(crate) fn fit_size(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let (width, height) = (width.max(2), height.max(2));
    // The stage's box: at least a 2 × 2 frame fits, and nothing beyond the slot's area.
    let (max_w, max_h) = (max_w.max(2).min(MAX_SIDE), max_h.max(2).min(MAX_SIDE));
    // A video that already fits keeps its own size, odd sides and all.
    if width <= max_w && height <= max_h && fits(width, height) { return (width, height); }
    // Scale down to the box, then to the slot's area if it is still too big.
    let mut scale = (max_w as f64 / width as f64).min(max_h as f64 / height as f64);
    if !fits(width, height) { scale = scale.min((MAX_AREA as f64 / (width as f64 * height as f64)).sqrt()); }
    let fit = |side: u32, max: u32| (((side as f64 * scale).round() as u32).max(2) & !1).min(max);
    (fit(width, max_w), fit(height, max_h))
}
```
不变量：返回值 `fits(w, h)` 恒成立。`.round()` 可能让面积超出一两个像素，所以面积分支缩放后对结果再做一次 `fits` 检查，不满足则两边各减 2（偶数步进），循环至满足——最多一两次。以 **单测穷举** `fits` 恒成立为准（见 §7）。

### 3.3 `write_frame` / `read_frame`
```rust
if !fits(width, height) { return self.header().write_seq.load(Ordering::Relaxed); }   // write
if slot >= SLOT_COUNT || !fits(width, height) { return None; }                        // read
```

### 3.4 `Command::Open` 夹取
`video_host::open`：`max_w: options.max_w.max(2).min(MAX_SIDE), max_h: options.max_h.max(2).min(MAX_SIDE)`（替换现有 `clamp(1, MAX_W)` / `clamp(1, MAX_H)`）。

### 3.5 `fake::Player`（测试替身）
`(max_w.clamp(2, 64), max_h.clamp(2, 36))` → 保持（它模拟的是"stage 很小"的情况，`write_frame` 的 `fits` 对 64×36 恒成立）。竖屏端到端由 `MappedFrames` 单测与 GPUI 测试覆盖，不需要改。

## 4. 竖屏 stage 布局与控制条

### 4.1 `video_look`
> **实现偏差（已实施）**：设计原写“`floating()` 签名与行为不变，竖屏留白条自带一份等价 pill 样式”。实施时改为把 pill 样式抽成 `pill(pill) -> Stateful<Div>`，`floating()` 改为调用它（`floating = pill() + 绝对定位`）。理由：行为逐字节等价（同样的元素树、同样的样式），却避免了 10 行样式重复；`floating()` 的 3 个其他调用者（`page_controls`、`zoom_chip`、`doc_zoom_chip`）测试全部不变。`video_controls(view, cx, float: bool)`：`float=true` 走 `floating()`，`false` 返回裸 `pill()` 由竖屏留白条放置。

```rust
let portrait = portrait_fit(&preview.body).is_some();
let picture = match view.image() {
    Some(image) => img(..).size_full().object_fit(ObjectFit::Contain).into_any_element(),
    None => ..,
};
// In a portrait card the picture has the stage above the control bar's strip; the bar sits on
// that strip and never on the picture.
let stage = div().id("ql-video").relative().size_full()
    .when(portrait, |d| d.flex().flex_col()
        .child(div().flex_1().min_h_0().flex().items_center().justify_center()
            .debug_selector(|| "ql-video-picture".into())
            .child(picture))
        .child(div().flex_none().h(video_bar_room()).flex().items_center().justify_center()
            .debug_selector(|| "ql-video-bar".into())
            .child(self.video_controls(view, cx))))
    .when(!portrait, |d| d.child(picture).child(self.video_controls(view, cx)));
```
`debug_selector` 放在画面区容器上（不是 `stage`），供测试取 bounds。竖屏时控制条不再经 `floating()` 的绝对定位：留白条是普通 flex 行，控制条内容居中放在里面。为避免 `floating()` 内部样式（圆角、阴影、`occlude`）在两条路径上分叉，抽 `video_controls_bar(view, cx) -> Stateful<Div>`（纯内容：`occlude`、圆角、背景、阴影、`h_ctl + s_4`），竖屏留白条直接包它；`floating()` 签名与行为不变，横屏仍走它。

### 4.2 高度对齐
`look_card_for` 为控制条预留的高度与 `video_look` 留白条的高度必须是同一个值：新常量函数 `video_bar_room() = theme::h_ctl() + theme::s_4() + theme::s_8()`（≈ 52 逻辑像素：控件高、`floating` 的内边距、上下各留一点），两处共用。不复用 `pdf_pad_bottom()`（56）：那是 PDF 翻页控件的高度，恰好相近但语义不同，各自演化时不应互相牵连。

## 5. 数据流（时序）

```
Space ─► toggle_quick_look ─► sync_video_session ─► open_video_player(path, { max_w: long, max_h: long })
                                                           │ (bg thread) spawn arke.exe --video-host
Ready(meta 1080×1920) ◄── host ─ fit_size(1080,1920,long,long) = (1080,1920)*  *若 long≥1920
     │                                                   else scaled to fit area/box
     ▼
handle_video_event → view.meta = Some → cx.notify()
     ▼
render_quick_look → portrait_fit(&body) = Some → look_card_for → 竖版卡片 (一步到位)
video_look → portrait = true → 画面区 + 底部留白条(控制条)
Frame ─► view.live = image(1080×1920 RenderImage) → img Contain 居中
```

## 6. 兼容性与风险

- **协议兼容**：`Command::Open` 字段不变，JSON 不变；旧 host 二进制与新父进程混用（不存在：同一 exe）。
- **面积校验安全**：`write_frame` 用 `stride × height ≤ SLOT_BYTES` 二次校验保留（现有 `src.len()` 检查），即便 `fits` 有 1px 误差也不会越界写。
- **`look_card_for` 的最小宽度** `look_hints_min_w()=640`：极小窗口（<640 宽）时 `.min(plain.width)` 保证不超出窗口。
- **回归面**：`look_card()` 签名保留，所有非竖屏路径逐字节不变；`fit_size` 对所有现有测试用例结果不变（面积分支仅对 `w×h > 2,073,600` 生效，现有用例最大 3840×2160 → 走 box 缩放后 1920×1080 恰好 `fits`）。
- **回滚**：单 commit，revert 即可；无持久化数据。

## 7. 测试矩阵

| 层 | 测试 | 断言 |
| --- | --- | --- |
| `video_host::tests` | `frames_fit_the_stage_without_upscaling`（扩） | `fit_size(1080,1920,1126,1126)==(632,1124)`(偶数)；`fit_size(1080,1920,1920,1920)==(1080,1920)`；`fit_size(3840,2160,1920,1920)==(1920,1080)` |
| `video_host::tests` | `fit_size_never_exceeds_the_slot` | 穷举 `w,h ∈ 1..=4000`（步长抽样）+ 随机 10k：结果 `fits` 恒真 |
| `video_host::tests` | `a_portrait_frame_fits_a_slot` | `write_frame(1080,1920)` 读回同尺寸；`write_frame(1921,1080)`/`(1081,1920)` 被拒（seq 不变） |
| `explorer_preview::tests` | `quick_look_card_follows_the_window`（保留） | 不变 |
| `explorer_preview::tests` | `a_portrait_video_gets_a_tall_card` | `look_card_for(viewport, Some((1080,1920)))`：height == `look_card.height`；width ≥ `look_hints_min_w`；width < `look_card.width`；`look_card_for(viewport, Some((1920,1080))) == look_card(viewport)`；`Some((1,1))` 方形 → 不变 |
| `tests_preview_video` | `a_portrait_video_gets_a_tall_card` (gpui) | `clip` 1280×800：Space → Ready(1080×1920) → `cx.debug_bounds("quick-look")` 宽 < 高；`ql-video-controls` 底 ≤ 画面 bounds 顶… 实际：controls.top ≥ picture.bottom；`open_video_player` 的 `max_w == max_h`（长边） |
| `tests_preview_video` | `a_landscape_video_keeps_the_wide_card` | Ready(1920×1080) → 卡片 bounds == 现有横版尺寸；controls 与现状一致 |
| `tests_preview_video` | `stepping_between_portrait_and_landscape_resizes_the_card` | ↓ 切换后每次 `Ready` 卡片比例正确 |

## 8. 规范更新（Phase 3.3）
`media-hosts.md` §3 "Shared frames"：补一句 "A frame fits a slot when `width × height ≤ 1920 × 1080` and each side ≤ 1920 (an area limit, so portrait frames pass at full size); `fit_size` never upscales and always returns a size that fits."
