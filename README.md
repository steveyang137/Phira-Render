# phira-renderer

一个只负责“谱面 → 某一时刻二值画面”的 Rust Library。

当前支持：

- `.pez` / ZIP 谱面包；
- 解包后的谱面目录（读取 `info.txt` / `info.yml` 中的 `Chart`）；
- RPE JSON；
- Phigros 原生 PGR JSON（`formatVersion` 1、3）；
- PhiEdit PEC 文本谱面；
- BPM 变化、判定线位移/旋转/透明度/缩放/速度事件；
- Tap、Hold、Flick、Drag 和父子判定线；
- 隐藏辅助判定线上的 Fake Note / 视觉特效 Note；
- 内置 Phigros Origin Note 材质的 1-bit 黑白蒙版（含多押样式和 Hold 三段拉伸）；
- 任意固定分辨率的 `0/1` 二值 `Frame`；
- 固定 FPS 帧迭代和可选的 MSB-first 位打包。

本 crate 不加载音乐或背景，不使用 GPU，也不包含 PNG 编码、USB、串口、Pico、PIO、DMA 或其他硬件通信。

```rust
use phira_renderer::{Chart, Renderer};

let chart = Chart::load("chart.pez")?;
let renderer = Renderer::new(chart, 160, 200);

let frame = renderer.render(10.0);
assert_eq!(frame.pixels.len(), 160 * 200);
assert!(frame.pixels.iter().all(|pixel| *pixel <= 1));

// 如需每像素 1 bit 的通用数据：160 × 200 => 4000 bytes。
let packed = frame.packed_msb_first();
assert_eq!(packed.len(), 4000);
# Ok::<(), phira_renderer::ChartError>(())
```

生成一段固定帧率的画面：

```rust
# use phira_renderer::{Chart, Renderer};
# let chart = Chart::from_json(r#"{
#   "META":{"offset":0},
#   "BPMList":[{"bpm":120,"startTime":[0,0,1]}],
#   "judgeLineList":[]
# }"#)?;
let renderer = Renderer::new(chart, 160, 200);
for frame in renderer.frames(0.0, 60.0, 60.0) {
    // 保存、预览、压缩或发送均由外部程序决定。
    consume(frame);
}
# fn consume(_: phira_renderer::Frame) {}
# Ok::<(), phira_renderer::ChartError>(())
```

`Renderer::render(time)` 将 `time` 解释为音频时间，并应用谱面元数据中的 offset；如果调用者已经持有谱面相对时间，可使用 `render_chart_time(time)`。

长按音符沿判定线方向拉伸主体。如果亮度阈值使长按主体的尾端空心，渲染器用同一蒙版另一端相应行的实心横截面补亮。头尾分别按图集采样。

## EL-Term GUI 与离线导出

EL-Term GUI 的可选 `phira` 功能使用本仓库根目录的 `phira-renderer` crate，调用 `Chart::load` 和 `Renderer::render`。GUI 的 Cargo 清单固定 Git revision，本地开发也可通过 Cargo patch 指向相邻的 Phira-Render 检出目录。升级 GUI 依赖时，应在 GUI 仓库更新其 revision 和锁文件。

硬件工程早期的 RPE 工具保存在 [legacy/rpe-cli](legacy/rpe-cli/README.md)。它有独立的 Cargo 清单与锁文件，支持 inspect、单帧或序列 JSON、PNG 和 FFmpeg 视频导出。它用毫秒表示歌曲时间，帧序列从零开始并包含落在采样点的末帧。根库使用秒，`frames(start, end, fps)` 的结束时间为开区间。需要复现旧导出结果时，使用该子项目。

从仓库根目录运行两套回归：

```sh
cargo test --locked
cargo test --locked --manifest-path legacy/rpe-cli/Cargo.toml
```

根库的 `render_raw` 示例向标准输出写入逐帧灰度像素（0 或 255，每像素一字节）：

```sh
cargo run --release --example render_raw -- chart.pez 2 60 640 400 > frames.gray
```
