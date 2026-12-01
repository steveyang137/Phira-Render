# phira-renderer

一个只负责“谱面 → 某一时刻二值画面”的 Rust Library。

PC 端另有独立的 [RPE 黑白播放器](tools/rpe-player/README.md)，可按全 Perfect 时机导出 JSON、PNG 或 640×400 / 120 FPS 视频。[查看谱面 26795 的视频预览](test/chart-26795/previews/chart-26795-120fps.mp4)。

当前支持：

- `.pez` / ZIP 谱面包；
- 解包后的谱面目录（读取 `info.txt` / `info.yml` 中的 `Chart`）；
- RPE JSON；
- Phigros 原生 PGR JSON（`formatVersion` 1、3）；
- PhiEdit PEC 文本谱面；
- BPM 变化、判定线位移/旋转/透明度/缩放/速度事件；
- Tap、Hold、Flick、Drag 和父子判定线；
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
