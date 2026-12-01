# phira-renderer

一个面向 PC 的最小 RPE/Phira 谱面渲染器：

```text
chart.json -> RPE parser -> BPM/event timeline -> 640x400 renderer -> Vec<Frame>
```

它不依赖窗口、OpenGL、音频或 Phira 资源包，输出的每个像素只有两种状态：

```text
0 = black
1 = white
```

## 已实现

- 解析 `META`、`BPMList`、`judgeLineList`。
- 使用 `META.duration`（秒）覆盖 note/事件末尾时间，避免完整帧序列截断歌曲尾部。
- 解析 Tap/Hold/Flick/Drag 四种 note。
- 默认按全 Perfect 自动播放。Tap、Drag、Flick 到达谱面命中时间即消失，Hold 从起拍开始在判定线上收短，到尾拍消失。视频按精确帧时刻采样，JSON 的 `timestamp` 以向下取整的毫秒记录。
- 将 `startTime/endTime` 从 RPE 三元组转换为毫秒。
- 支持多段 BPM。
- 支持 judge line 的 `alphaEvents`、`moveXEvents`、`moveYEvents`、`rotateEvents`、`speedEvents`。
- 支持基础线性、Sine、Quad easing；其余 easing 和 Bezier 会退化为线性。
- 用速度事件积分得到 judge line 的纵向高度，实现基本下落动画。
- 按 Phira 默认资源包的 `lineLength: 6.0` 绘制普通 judge line，避免旋转后的线变成短竖线。
- 按 `NOTE_WIDTH_RATIO_BASE = 0.13175016` 绘制 Tap/Drag/Flick 长条 note；Hold 使用可见的粗线主体。
- 保留透明 judge line 上的 note：Phira 的 line alpha 只隐藏线本身，不会把附着 note 一起丢掉。
- 使用 chart aspect ratio 和 viewport aspect ratio 处理旋转线的纵向投影，并翻转 RPE 世界 Y 轴到 framebuffer 行坐标。
- 各事件层独立采样并相加。子线的位置跟随父线旋转，方向由 `rotateWithFather` 控制，线的透明度独立采样。
- 输出单帧 `Framebuffer` 或完整 `Vec<Frame>`。

## 运行

```bash
# 从仓库根目录进入播放器目录
cd tools/rpe-player
cargo test

# Step 1/2: 解析并打印规范化后的 note
cargo run -- inspect examples/minimal_chart.json

# Step 3: 在 song clock = 500 ms 生成单帧；输出 ASCII 预览
cargo run -- frame examples/minimal_chart.json 500 --ascii

# Step 3: 输出 JSON 形式的单帧，pixels 为长度 640*400 的 0/1 数组
cargo run -- frame examples/minimal_chart.json 500 > frame.json

# Step 4: 以 120 FPS 输出完整动画帧序列
cargo run -- render examples/minimal_chart.json 120 frames.json

# 辅助工具：单帧 JSON -> PNG，放大 2 倍查看
cargo run --bin json2png -- frame.json frame.png --scale 2

# 辅助工具：帧序列 JSON -> PNG 目录；只转换前 30 帧
cargo run --bin json2png -- frames.json preview-frames --width 640 --height 400 --limit 30

# 直接逐帧送入 FFmpeg，生成 640x400 / 120 FPS 视频
cargo run --release --bin render_video -- \
  ../../test/chart-26795/package/60810967.json 120 \
  chart-26795-120fps.mp4
```

`render(chart, fps)` 的输出元素为：

```rust
pub struct Frame {
    pub timestamp: u64,
    pub pixels: Vec<u8>,
}
```

`render` 命令逐帧写紧凑 JSON。Rust 调用方可以用 `Renderer::frames` 逐帧消费，`render(chart, fps)` 仍收集整个 `Vec<Frame>`。26795 在 120 FPS 下的完整 JSON 约 7.64 GB。

默认画布为 640x400，`pixels[y * width + x]` 是一个像素；因此每帧有 256,000 个 0/1 像素。

## Phira/RPE 源码研究结论

本项目对照的上游实现是：

- [`prpr/src/parse/rpe.rs`](https://github.com/TeamFlos/phira/blob/main/prpr/src/parse/rpe.rs)：RPE JSON 结构、note 解析、judge line 事件解析。
- [`prpr/src/core.rs`](https://github.com/TeamFlos/phira/blob/main/prpr/src/core.rs)：`Triple` 和 `BpmList` 的时间换算。
- [`prpr/src/core/line.rs`](https://github.com/TeamFlos/phira/blob/main/prpr/src/core/line.rs)：judge line 状态、父子线和 `height = integral(speed)`。
- [`prpr/src/core/note.rs`](https://github.com/TeamFlos/phira/blob/main/prpr/src/core/note.rs)：note 到 judge line 的相对位置和 Hold 绘制逻辑。
- [Phira RPE 扩展文档](https://teamflos.github.io/phira-docs/chart-standard/chart-format/rpe/extend.html)：RPE easing、Texture、attachUI 等扩展字段。

### RPE 时间表示

RPE 使用 `[i, n, d]` 表示一个 beat 坐标：

```text
beat = i + n / d
```

它不是“按 4 拍换算的小节编号”；上游 `Triple::beats()` 直接按上述公式计算。

`BPMList` 是按 beat 排列的 BPM 段。上游 `BpmList::new` 对每个 BPM 变化点保存 `(beat, time, bpm)`，换算公式为：

```text
time_ms = segment_time_ms + (beat - segment_start_beat) * 60000 / segment_bpm
```

所以：

```text
[0, 0, 1] at 120 BPM -> 0 ms
[2, 0, 1] at 120 BPM -> 1000 ms
[4, 0, 1] at 120 BPM -> 2000 ms
```

本项目的 [`timeline/mod.rs`](src/timeline/mod.rs) 同时实现了反向换算 `ms -> beat`，方便以后处理按时间驱动的事件。

### note 数据

上游 `RPENote` 中与本项目有关的字段如下：

| RPE 字段 | 语义 | 本项目规范化结果 |
| --- | --- | --- |
| `type` | `1` Tap、`2` Hold、`3` Flick、`4` Drag | `NoteType` |
| `startTime` | 出现/命中 beat | `time_ms` |
| `endTime` | Hold 尾部 beat | `end_time_ms`、`duration_ms` |
| `positionX` | 相对 judge line 的横向坐标 | `position_x = positionX / 675` |
| `yOffset` | 相对纵向偏移 | `y_offset` |
| `speed` | note 的速度倍率 | `speed` |
| `size` | note 大小倍率 | `size` |
| `alpha` | 0--255 透明度 | 0--1 `alpha` |
| `visibleTime` | 预显时间，RPE 单位按秒使用 | `visible_time_ms` |
| `above` | note 在线的哪一侧 | `above` |
| `isFake` | 是否 fake note | `fake` |

因此获取 note 的核心步骤是：

```text
startTime -> BpmTimeline::beat_time_to_ms -> Note::time_ms
endTime   -> BpmTimeline::beat_time_to_ms -> Note::end_time_ms
type      -> NoteType
positionX -> position_x / (1350 / 2)
```

### judge line 数据和事件

RPE judge line 的核心字段是 `Name`、`Texture`、`father`、`rotateWithFather`、`eventLayers`、`notes`、`isCover`、`zOrder`。

一个事件包含：

```json
{
  "startTime": [2, 0, 1],
  "endTime": [4, 0, 1],
  "easingType": 1,
  "start": 0,
  "end": 100
}
```

事件时间仍然是 beat 坐标，必须先经过 BPM 时间轴。事件属性与上游换算关系为：

```text
alpha:  value / 255
moveX:  value * 2 / 1350
moveY:  value * 2 / 900
rotate: -value (degrees)
speed:  用于积分得到 line height
```

在 Phira/prpr 中，judge line 的纵向运动不是直接把速度当作位置，而是：

```text
height(t) = integral(speed(t) * 10 / 45 / HEIGHT_RATIO, 0..t)
```

note 在时间 `t` 的相对距离可以简化为：

```text
distance = (height(note.time) - height(t)) * note.speed
```

本项目把 `above=true` 的 note 放在线上方，把 `above=false` 的 note 放在线下方；note 到达 note time 时与 judge line 重合。

默认 `RenderConfig` 还使用谱面资源包的两个几何参数：

```text
line_half_length_norm = 6.0
note_half_length_norm = 0.13175016
```

所以 Tap/Drag/Flick 不再退化成一个像素点，而是会沿 judge line 方向显示成长条；在 1-bit 输出中，纹理的颜色和发光效果统一折叠成白色实体。

### META.offset 的时钟方向

Phira 在游戏场景中先得到播放时钟，再执行：

```text
chart_time = song_clock - (chart_offset + info_offset + user_offset)
```

本项目只保留 `META.offset`，并使用：

```text
chart_time_ms = song_time_ms - chart.offset_ms
```

因此 `Frame.timestamp` 是 song clock；如果只想按 chart-local time 采样，可以把 `META.offset` 设为 0。

## Rust 结构

```text
src/
├── chart/
│   └── structs.rs       # Chart/Note/JudgeLine/ScalarEvent
├── parser/
│   └── rpe.rs           # RPE JSON -> 规范化 Chart
├── timeline/
│   └── mod.rs           # BPM、事件采样、速度积分、line state
├── renderer/
│   └── mod.rs           # 1-bit framebuffer、单帧和 FPS 序列
├── bin/
│   ├── json2png.rs      # 单帧/帧序列 JSON -> PNG
│   └── render_video.rs   # 逐帧 framebuffer -> FFmpeg 视频
├── lib.rs
└── main.rs              # inspect/frame/render CLI
```

## 当前明确忽略的内容

- 评分、判定输入、combo、replay。
- 贴图、GIF、文字线、paint、shader、粒子和 hit effect。
- note `alphaControl/sizeControl/posControl/yControl`。
- 复杂 easing 的精确曲线和 RPE Bezier。
- 完整 Phira 资源包、音频和 UI。

这些内容不会污染当前的 framebuffer API；如果以后需要扩展，优先在 `timeline` 增加新的状态，再在 `renderer` 增加对应的二值化绘制规则。

## 推荐开发顺序

1. `inspect` 验证真实 `chart.json` 的 note 时间、类型和位置。
2. 对照串口/SPI 协议决定 `Frame.pixels` 是否需要进一步打包为每 8 像素一个字节。
3. 为真实谱面增加 golden-frame 测试。
4. 再考虑把 `f64` 时间轴替换为定点整数，以便移植到 RP2040。
