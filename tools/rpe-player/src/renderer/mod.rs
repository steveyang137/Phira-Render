use serde::Serialize;

use crate::{
    chart::{Chart, Note, NoteType, TimeMs},
    timeline::{JudgeLineState, LineRuntime, Timeline, TimelineError},
};

pub const DEFAULT_WIDTH: usize = 640;
pub const DEFAULT_HEIGHT: usize = 400;
const DEFAULT_CHART_ASPECT_RATIO: f64 = 16.0 / 9.0;
/// Phira's default resource pack uses a note texture whose half-width is
/// `NOTE_WIDTH_RATIO_BASE` in chart/world coordinates.
const DEFAULT_NOTE_HALF_LENGTH_NORM: f64 = 0.13175016;

#[derive(Clone, Debug)]
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    /// Row-major pixels. `0` is black and `1` is white.
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width.saturating_mul(height)],
        }
    }

    pub fn clear(&mut self) {
        self.pixels.fill(0);
    }

    pub fn get(&self, x: usize, y: usize) -> u8 {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x]
        } else {
            0
        }
    }

    pub fn set(&mut self, x: i32, y: i32, value: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        self.pixels[y as usize * self.width + x as usize] = if value == 0 { 0 } else { 1 };
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32) {
        let (x, y) = (i64::from(x), i64::from(y));
        let (right, bottom) = (x + i64::from(width), y + i64::from(height));
        for row in y.min(bottom).max(0)..y.max(bottom).min(self.height as i64) {
            self.fill_span(row as usize, x.min(right), x.max(right) - 1);
        }
    }

    fn fill_span(&mut self, row: usize, left: i64, right: i64) {
        let left = left.max(0) as usize;
        let end = (right + 1).clamp(0, self.width as i64) as usize;
        if left < end {
            let start = row * self.width;
            self.pixels[start + left..start + end].fill(1);
        }
    }

    pub fn fill_diamond(&mut self, cx: i32, cy: i32, radius: i32) {
        let (cx, cy, r) = (i64::from(cx), i64::from(cy), i64::from(radius.max(0)));
        for row in (cy - r).max(0)..=(cy + r).min(self.height as i64 - 1) {
            let half = r - (row - cy).abs();
            self.fill_span(row as usize, cx - half, cx + half);
        }
    }

    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32) {
        let (mut x0, mut y0) = (i64::from(x0), i64::from(y0));
        let (mut x1, mut y1) = (i64::from(x1), i64::from(y1));
        if y0 > y1 {
            std::mem::swap(&mut x0, &mut x1);
            std::mem::swap(&mut y0, &mut y1);
        }
        let thickness = i64::from(thickness.max(1));
        let lo = (thickness - 1) / 2;
        let hi = thickness / 2;
        if x0.max(x1) + hi < 0 || x0.min(x1) - lo >= self.width as i64 {
            return;
        }
        // Intersect a square brush swept along the segment with visible scanlines.
        let dy = (y1 - y0) as f64;
        let x_at =
            |row: f64| x0 as f64 + (x1 - x0) as f64 * ((row - y0 as f64) / dy).clamp(0.0, 1.0);
        for row in (y0 - lo).max(0)..=(y1 + hi).min(self.height as i64 - 1) {
            let (a, b) = if y0 == y1 {
                (x0, x1)
            } else {
                (
                    x_at((row - hi) as f64 - 0.5).round() as i64,
                    x_at((row + lo) as f64 + 0.5).round() as i64,
                )
            };
            self.fill_span(row as usize, a.min(b) - lo, a.max(b) + hi);
        }
    }

    pub fn as_rows(&self) -> impl Iterator<Item = &[u8]> {
        self.pixels.chunks(self.width.max(1))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Frame {
    pub timestamp: u64,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderConfig {
    pub width: usize,
    pub height: usize,
    /// Chart aspect ratio from `info.yml`. The active viewport may be
    /// narrower; Phira clamps the camera aspect ratio to the viewport.
    pub aspect_ratio: f64,
    pub line_thickness: i32,
    pub note_radius: i32,
    /// Half-length of a regular note in normalized chart coordinates.
    pub note_half_length_norm: f64,
    pub note_thickness: i32,
    pub hold_thickness: i32,
    pub approach_window_ms: TimeMs,
    /// Optional extra display time for playable Tap/Drag/Flick notes.
    /// Zero gives perfect autoplay, with the hit instant excluded.
    pub post_hit_ms: TimeMs,
    pub line_half_length_norm: f64,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            aspect_ratio: DEFAULT_CHART_ASPECT_RATIO,
            line_thickness: 2,
            note_radius: 4,
            note_half_length_norm: DEFAULT_NOTE_HALF_LENGTH_NORM,
            note_thickness: 6,
            hold_thickness: 6,
            approach_window_ms: 2_000.0,
            post_hit_ms: 0.0,
            // Phira's default chart resource uses `lineLength: 6.0`.
            // Keeping this in world coordinates is important: rotated lines
            // must still extend far enough to cross the viewport.
            line_half_length_norm: 6.0,
        }
    }
}

pub struct Renderer {
    pub config: RenderConfig,
    pub timeline: Timeline,
    line_runtimes: Vec<LineRuntime>,
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("invalid renderer FPS: {0}")]
    InvalidFps(u32),
    #[error("invalid framebuffer dimensions or aspect ratio")]
    InvalidViewport,
    #[error("invalid chart timeline: {0}")]
    Timeline(#[from] TimelineError),
}

impl Renderer {
    pub fn new(chart: &Chart, config: RenderConfig) -> Result<Self, RenderError> {
        if config.width == 0
            || config.height == 0
            || config.width > i32::MAX as usize
            || config.height > i32::MAX as usize
            || config.width.checked_mul(config.height).is_none()
            || !config.aspect_ratio.is_finite()
            || config.aspect_ratio <= 0.0
        {
            return Err(RenderError::InvalidViewport);
        }
        Ok(Self {
            config,
            timeline: Timeline::from_chart(chart)?,
            line_runtimes: chart.judge_lines.iter().map(LineRuntime::new).collect(),
        })
    }

    /// Render one frame at a song-clock timestamp in milliseconds.
    ///
    /// `META.offset` is applied in the same direction as Phira: chart-local
    /// time is `song_time - offset`.
    pub fn frame(&self, chart: &Chart, song_time_ms: u64) -> Framebuffer {
        self.frame_at(chart, song_time_ms as f64)
    }

    fn frame_at(&self, chart: &Chart, song_time_ms: TimeMs) -> Framebuffer {
        let mut framebuffer = Framebuffer::new(self.config.width, self.config.height);
        let chart_time_ms = self.timeline.chart_time_ms(song_time_ms, chart.offset_ms);
        let line_states = self.world_line_states(chart, chart_time_ms);

        let mut order: Vec<usize> = (0..chart.judge_lines.len()).collect();
        order.sort_by_key(|id| (chart.judge_lines[*id].z_order, *id));

        for line_id in &order {
            let state = line_states[*line_id];
            if state.alpha < 0.0 {
                continue;
            }
            if state.alpha > 0.0 {
                self.draw_judge_line(&mut framebuffer, state);
            }
            // Phira's line alpha controls the judge-line texture itself. It
            // does not suppress the notes attached to that line.
            self.draw_line_notes(&mut framebuffer, chart, *line_id, state, chart_time_ms);
        }

        framebuffer
    }

    pub fn render(&self, chart: &Chart, fps: u32) -> Result<Vec<Frame>, RenderError> {
        Ok(self.frames(chart, fps)?.collect())
    }

    pub fn frames<'a>(
        &'a self,
        chart: &'a Chart,
        fps: u32,
    ) -> Result<impl Iterator<Item = Frame> + 'a, RenderError> {
        let end = (chart.duration_ms + chart.offset_ms as f64).max(0.0).ceil() as u64;
        self.frames_in_range(chart, fps, 0, end)
    }

    fn frames_in_range<'a>(
        &'a self,
        chart: &'a Chart,
        fps: u32,
        start: u64,
        end: u64,
    ) -> Result<impl Iterator<Item = Frame> + 'a, RenderError> {
        if fps == 0 {
            return Err(RenderError::InvalidFps(fps));
        }
        // Include precisely the frames whose integer millisecond timestamp is in range.
        let count = if end < start {
            0
        } else {
            ((u128::from(end - start) + 1) * u128::from(fps)).div_ceil(1000)
        };
        Ok((0..count).map(move |i| {
            let timestamp = start + (i * 1000 / u128::from(fps)) as u64;
            Frame {
                timestamp,
                // Keep sub-millisecond precision at the judgement boundary.
                pixels: self
                    .frame_at(chart, start as f64 + (i * 1000) as f64 / f64::from(fps))
                    .pixels,
            }
        }))
    }

    pub fn render_range(
        &self,
        chart: &Chart,
        fps: u32,
        start_ms: u64,
        end_ms: u64,
    ) -> Result<Vec<Frame>, RenderError> {
        Ok(self
            .frames_in_range(chart, fps, start_ms, end_ms)?
            .collect())
    }

    fn world_line_states(&self, chart: &Chart, chart_time_ms: f64) -> Vec<WorldLineState> {
        let local: Vec<JudgeLineState> = chart
            .judge_lines
            .iter()
            .enumerate()
            .map(|(id, _)| self.line_runtimes[id].state_at(chart_time_ms))
            .collect();
        let mut world = vec![WorldLineState::default(); chart.judge_lines.len()];
        let mut visiting = vec![false; chart.judge_lines.len()];
        for id in 0..chart.judge_lines.len() {
            self.resolve_world_state(id, chart, &local, &mut world, &mut visiting);
        }
        world
    }

    fn resolve_world_state(
        &self,
        id: usize,
        chart: &Chart,
        local: &[JudgeLineState],
        world: &mut [WorldLineState],
        visiting: &mut [bool],
    ) -> WorldLineState {
        if world[id].resolved {
            return world[id];
        }
        if visiting[id] {
            // The parser rejects cycles; this guard keeps Renderer safe for a
            // manually constructed Chart as well.
            return WorldLineState::from_local(local[id]);
        }
        visiting[id] = true;

        let local_state = WorldLineState::from_local(local[id]);
        let resolved = if let Some(parent_id) = chart.judge_lines[id].parent {
            if parent_id < chart.judge_lines.len() && parent_id != id {
                let parent = self.resolve_world_state(parent_id, chart, local, world, visiting);
                let radians = parent.rotation_deg.to_radians();
                let aspect = self.effective_aspect_ratio();
                WorldLineState {
                    x: parent.x + local_state.x * radians.cos()
                        - local_state.y / aspect * radians.sin(),
                    y: parent.y
                        + aspect * local_state.x * radians.sin()
                        + local_state.y * radians.cos(),
                    rotation_deg: if chart.judge_lines[id].rotate_with_parent {
                        parent.rotation_deg + local_state.rotation_deg
                    } else {
                        local_state.rotation_deg
                    },
                    alpha: local_state.alpha,
                    height: local_state.height,
                    resolved: true,
                }
            } else {
                local_state
            }
        } else {
            local_state
        };

        visiting[id] = false;
        world[id] = resolved;
        resolved
    }

    fn draw_judge_line(&self, framebuffer: &mut Framebuffer, state: WorldLineState) {
        let left = self.world_to_pixel(
            state.x,
            state.y,
            -self.config.line_half_length_norm,
            0.0,
            state.rotation_deg,
        );
        let right = self.world_to_pixel(
            state.x,
            state.y,
            self.config.line_half_length_norm,
            0.0,
            state.rotation_deg,
        );
        framebuffer.draw_line(left.0, left.1, right.0, right.1, self.config.line_thickness);
    }

    fn draw_line_notes(
        &self,
        framebuffer: &mut Framebuffer,
        chart: &Chart,
        line_id: usize,
        line_state: WorldLineState,
        chart_time_ms: f64,
    ) {
        let line = &chart.judge_lines[line_id];
        let line_height_now = line_state.height;

        for note_index in &line.note_indices {
            let note = &chart.notes[*note_index];
            if note.size <= 0.0 || note.alpha <= 0.0 || !self.note_is_visible(note, chart_time_ms) {
                continue;
            }

            let start_height = self.line_runtimes[line_id].height_at(note.time_ms);
            if line.is_cover
                && chart_time_ms < note.time_ms
                && (start_height - line_height_now) * (note.speed as f64) < -0.001
            {
                continue;
            }
            if note.is_hold() {
                let head_height = if chart_time_ms >= note.time_ms {
                    line_height_now
                } else {
                    start_height
                };
                let head = self.note_point(note, line_state, head_height, line_height_now);
                let end_height = self.line_runtimes[line_id].height_at(note.end_time_ms);
                let tail = self.note_point(note, line_state, end_height, line_height_now);
                framebuffer.draw_line(head.0, head.1, tail.0, tail.1, self.config.hold_thickness);
                framebuffer.fill_diamond(head.0, head.1, self.config.note_radius.max(1));
                framebuffer.fill_diamond(tail.0, tail.1, self.config.note_radius.max(1));
            } else {
                let local_y = self.note_local_y(note, start_height, line_height_now);
                self.draw_note_shape(framebuffer, note, line_state, local_y);
            }
        }
    }

    fn note_is_visible(&self, note: &Note, chart_time_ms: f64) -> bool {
        let visible_before = if note.visible_time_ms > 0.0 {
            note.visible_time_ms
        } else {
            self.config.approach_window_ms
        };
        if chart_time_ms < note.time_ms - visible_before {
            return false;
        }
        if note.is_hold() || note.fake {
            chart_time_ms < note.end_time_ms
        } else {
            chart_time_ms < note.time_ms + self.config.post_hit_ms
        }
    }

    fn note_point(
        &self,
        note: &Note,
        line_state: WorldLineState,
        note_height: f64,
        current_line_height: f64,
    ) -> (i32, i32) {
        let local_y = self.note_local_y(note, note_height, current_line_height);
        self.world_to_pixel(
            line_state.x,
            line_state.y,
            note.position_x as f64,
            local_y,
            line_state.rotation_deg,
        )
    }

    fn note_local_y(&self, note: &Note, note_height: f64, current_line_height: f64) -> f64 {
        let distance = (note_height - current_line_height) * note.speed as f64;
        // RPE's `above` side is positive in the camera/world Y direction.
        // The framebuffer rows run downward, so the final projection below
        // performs the screen-space Y flip.
        let side = if note.above { 1.0 } else { -1.0 };
        side * (distance + note.y_offset as f64)
    }

    fn draw_note_shape(
        &self,
        framebuffer: &mut Framebuffer,
        note: &Note,
        line_state: WorldLineState,
        local_y: f64,
    ) {
        let scale = f64::from(note.size);
        let half_length = self.config.note_half_length_norm * scale;
        let left = self.world_to_pixel(
            line_state.x,
            line_state.y,
            note.position_x as f64 - half_length,
            local_y,
            line_state.rotation_deg,
        );
        let right = self.world_to_pixel(
            line_state.x,
            line_state.y,
            note.position_x as f64 + half_length,
            local_y,
            line_state.rotation_deg,
        );
        let center = self.world_to_pixel(
            line_state.x,
            line_state.y,
            note.position_x as f64,
            local_y,
            line_state.rotation_deg,
        );
        let radius = ((self.config.note_radius as f64) * scale).round() as i32;
        match note.note_type {
            NoteType::Tap => {
                framebuffer.draw_line(left.0, left.1, right.0, right.1, self.config.note_thickness);
                framebuffer.fill_diamond(left.0, left.1, radius.max(1));
                framebuffer.fill_diamond(right.0, right.1, radius.max(1));
            }
            NoteType::Drag => {
                framebuffer.draw_line(
                    left.0,
                    left.1,
                    right.0,
                    right.1,
                    self.config.note_thickness.saturating_sub(1).max(2),
                );
                framebuffer.fill_diamond(left.0, left.1, radius.max(1));
                framebuffer.fill_diamond(right.0, right.1, radius.max(1));
            }
            NoteType::Flick => {
                framebuffer.draw_line(
                    left.0,
                    left.1,
                    right.0,
                    right.1,
                    self.config.note_thickness.saturating_add(1),
                );
                framebuffer.fill_diamond(center.0, center.1, radius.max(1));
            }
            NoteType::Hold => unreachable!("hold notes are drawn by draw_line_notes"),
        }
    }

    fn world_to_pixel(
        &self,
        line_x: f64,
        line_y: f64,
        local_x: f64,
        local_y: f64,
        rotation_deg: f64,
    ) -> (i32, i32) {
        let radians = rotation_deg.to_radians();
        let aspect = self.effective_aspect_ratio();
        let x = line_x + local_x * radians.cos() - local_y / aspect * radians.sin();
        // Phira's camera scales the vertical world axis by the active aspect
        // ratio. `local_y` is already in screen/chart-height units, while the
        // rotated local-x component still needs that camera scaling.
        let y = line_y + aspect * local_x * radians.sin() + local_y * radians.cos();
        (
            ((x + 1.0) * 0.5 * self.config.width as f64).round() as i32,
            ((1.0 - y) * 0.5 * self.config.height as f64).round() as i32,
        )
    }

    fn effective_aspect_ratio(&self) -> f64 {
        let viewport = if self.config.height == 0 {
            1.0
        } else {
            self.config.width as f64 / self.config.height as f64
        };
        self.config.aspect_ratio.max(0.1).min(viewport.max(0.1))
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct WorldLineState {
    x: f64,
    y: f64,
    rotation_deg: f64,
    alpha: f64,
    height: f64,
    resolved: bool,
}

impl WorldLineState {
    fn from_local(state: JudgeLineState) -> Self {
        Self {
            x: state.x,
            y: state.y,
            rotation_deg: state.rotation_deg,
            alpha: state.alpha,
            height: state.height,
            resolved: true,
        }
    }
}

/// Convenience API requested by the project brief. The chart is expected to
/// have come from `parse_rpe_*`, so the timeline is already validated.
pub fn render(chart: &Chart, fps: u32) -> Vec<Frame> {
    Renderer::new(chart, RenderConfig::default())
        .and_then(|renderer| renderer.render(chart, fps))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_rpe_str;

    const CHART: &str = r#"
    {
      "META": {"offset": 0},
      "BPMList": [{"bpm": 120, "startTime": [0,0,1]}],
      "judgeLineList": [{
        "Name": "main",
        "eventLayers": [{
          "speedEvents": [{"startTime": [0,0,1], "endTime": [8,0,1], "start": 1, "end": 1, "easingType": 1}]
        }],
        "notes": [{"type": 1, "startTime": [2,0,1], "endTime": [2,0,1], "positionX": 0, "speed": 1, "size": 1, "alpha": 255}]
      }]
    }
    "#;

    #[test]
    fn framebuffer_is_binary_and_has_expected_size() {
        let chart = parse_rpe_str(CHART).unwrap();
        let renderer = Renderer::new(&chart, RenderConfig::default()).unwrap();
        let frame = renderer.frame(&chart, 500);
        assert_eq!(frame.pixels.len(), DEFAULT_WIDTH * DEFAULT_HEIGHT);
        assert!(frame.pixels.iter().all(|pixel| *pixel == 0 || *pixel == 1));
        assert!(frame.pixels.contains(&1));
    }

    #[test]
    fn invisible_rotated_line_positions_notes_with_both_event_layers() {
        let chart = parse_rpe_str(
            r#"{
          "judgeLineList":[{"eventLayers":[
            {"moveXEvents":[{"start":-300,"end":-300}], "rotateEvents":[{"start":-90,"end":-90}],
             "alphaEvents":[{"start":0,"end":0}]},
            {"moveXEvents":[{"start":200,"end":200}], "speedEvents":null}],
            "notes":[{"type":4,"startTime":[2,0,1],"speed":0,"visibleTime":10}]}]
        }"#,
        )
        .unwrap();
        let renderer = Renderer::new(&chart, RenderConfig::default()).unwrap();
        let state = renderer.timeline.line_state(&chart.judge_lines[0], 500.0);
        assert!((state.x * 675.0 + 100.0).abs() < 1e-6);
        let frame = renderer.frame(&chart, 500);
        let x = ((1.0 - 100.0 / 675.0) * 320.0_f64).round() as usize;
        assert_eq!(frame.get(x, 235), 1);
        assert_eq!(frame.get(x, 300), 0);
    }

    #[test]
    fn perfect_autoplay_removes_short_notes_on_the_hit_frame() {
        for kind in [1, 3, 4] {
            let chart = parse_rpe_str(&format!(
                r#"{{
              "META":{{"offset":25}}, "BPMList":[{{"bpm":120,"startTime":[0,0,1]}}],
              "judgeLineList":[{{"eventLayers":[{{"alphaEvents":[{{"start":0,"end":0}}]}}],
                "notes":[{{"type":{kind},"startTime":[0,1,60],"speed":0}}]}}]
            }}"#
            ))
            .unwrap();
            let renderer = Renderer::new(&chart, RenderConfig::default()).unwrap();
            // Hit is 25 + 500/60 ms. Its 120 Hz video frame is labelled 33 ms.
            let frames = renderer.render_range(&chart, 120, 0, 42).unwrap();
            assert!(frames[3].pixels.contains(&1));
            assert_eq!(frames[4].timestamp, 33);
            assert!(!frames[4].pixels.contains(&1));
            assert!(!frames[5].pixels.contains(&1));
            assert!(renderer.frame(&chart, 33).pixels.contains(&1));
            assert!(!renderer.frame(&chart, 34).pixels.contains(&1));
        }
    }

    #[test]
    fn hold_head_stays_on_line_until_release() {
        let chart = parse_rpe_str(
            r#"{"judgeLineList":[{"eventLayers":[{"alphaEvents":[{"start":0,"end":0}]}],
            "notes":[{"type":2,"startTime":[1,0,1],"endTime":[3,0,1]}]}]}"#,
        )
        .unwrap();
        let renderer = Renderer::new(&chart, RenderConfig::default()).unwrap();
        let frame = renderer.frame(&chart, 1000);
        assert_eq!(frame.get(320, 200), 1);
        assert_eq!(frame.get(320, 185), 1);
        assert_eq!(frame.get(320, 225), 0);
        assert!(!renderer.frame(&chart, 1500).pixels.contains(&1));
    }

    #[test]
    fn stroke_width_and_clipping_work_at_extreme_coordinates() {
        let mut fb = Framebuffer::new(12, 8);
        fb.draw_line(i32::MIN, 3, i32::MAX, 3, 2);
        assert_eq!(fb.pixels.iter().filter(|v| **v == 1).count(), 24);
        assert_eq!(fb.get(12, 2), 0);
        fb.fill_diamond(i32::MAX, i32::MAX, 5);
    }

    #[test]
    fn render_uses_requested_fps() {
        let chart = parse_rpe_str(CHART).unwrap();
        let renderer = Renderer::new(&chart, RenderConfig::default()).unwrap();
        let frames = renderer.render_range(&chart, 120, 0, 100).unwrap();
        assert_eq!(frames.len(), 13);
        assert_eq!(frames[1].timestamp, 8);
    }
}
