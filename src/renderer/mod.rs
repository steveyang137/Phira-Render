//! Stateless, CPU-only binary chart rendering.

mod judge_line;
mod note;
mod texture;

use crate::{chart::Chart, frame::Frame};
use judge_line::{calculate_states, draw_judge_line};
use std::{collections::HashMap, error::Error, fmt};

/// Geometry options for the low-resolution monochrome renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderOptions {
    /// Judgment-line thickness in output pixels.
    pub line_thickness: f64,
    /// Note width as a fraction of the output width.
    pub note_width_ratio: f64,
    /// Minimum Note height and Hold-cap length in output pixels.
    pub note_thickness: f64,
    /// Short grace period after a note's end, useful when sampling exactly on
    /// a frame boundary.
    pub post_hit_visibility: f64,
    /// Alpha values below this threshold are treated as off.
    pub alpha_threshold: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            line_thickness: 1.5,
            note_width_ratio: 0.10,
            note_thickness: 2.0,
            post_hit_visibility: 1.0 / 60.0,
            alpha_threshold: 0.01,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RendererError(pub &'static str);

impl fmt::Display for RendererError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl Error for RendererError {}

/// Owns a parsed chart and renders arbitrary time points into binary frames.
#[derive(Clone, Debug)]
pub struct Renderer {
    chart: Chart,
    width: usize,
    height: usize,
    options: RenderOptions,
    multiple_hints: Vec<Vec<bool>>,
}

impl Renderer {
    /// Creates a renderer.  Zero-sized outputs are permitted and produce an
    /// empty frame; use [`Renderer::try_new`] when zero dimensions should be
    /// rejected at an API boundary.
    #[must_use]
    pub fn new(chart: Chart, width: usize, height: usize) -> Self {
        let multiple_hints = calculate_multiple_hints(&chart);
        Self {
            chart,
            width,
            height,
            options: RenderOptions::default(),
            multiple_hints,
        }
    }

    pub fn try_new(chart: Chart, width: usize, height: usize) -> Result<Self, RendererError> {
        if width == 0 || height == 0 {
            return Err(RendererError("frame width and height must be non-zero"));
        }
        width
            .checked_mul(height)
            .ok_or(RendererError("frame dimensions overflow usize"))?;
        Ok(Self::new(chart, width, height))
    }

    #[must_use]
    pub fn with_options(mut self, options: RenderOptions) -> Self {
        self.options = options;
        self
    }

    #[must_use]
    pub fn chart(&self) -> &Chart {
        &self.chart
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// Renders an audio-time position.  The chart metadata offset is applied.
    #[must_use]
    pub fn render(&self, time: f64) -> Frame {
        self.render_chart_time(time - self.chart.metadata.offset)
    }

    /// Renders a time that is already relative to the chart timeline.
    #[must_use]
    pub fn render_chart_time(&self, time: f64) -> Frame {
        let mut frame = Frame::new(self.width, self.height);
        if self.width == 0 || self.height == 0 {
            return frame;
        }
        let time = if time.is_finite() { time } else { 0.0 };
        let states = calculate_states(&self.chart, self.width, self.height, time);
        let mut order = (0..self.chart.lines.len()).collect::<Vec<_>>();
        order.sort_by_key(|index| (self.chart.lines[*index].z_order, *index));

        for index in &order {
            draw_judge_line(
                &mut frame,
                &self.chart.lines[*index],
                states[*index],
                &self.options,
            );
        }
        for index in order {
            note::draw_notes(
                &mut frame,
                &self.chart.lines[index],
                states[index],
                time,
                &self.options,
                &self.multiple_hints[index],
            );
        }
        frame
    }

    /// Produces frames in `[start, end)` at `fps` frames per second.
    #[must_use]
    pub fn frames(&self, start: f64, end: f64, fps: f64) -> Frames<'_> {
        Frames::new(self, start, end, fps)
    }
}

fn calculate_multiple_hints(chart: &Chart) -> Vec<Vec<bool>> {
    let mut counts = HashMap::<u64, usize>::new();
    for note in chart.lines.iter().flat_map(|line| &line.notes) {
        let key = if note.start_time == 0.0 {
            0.0_f64.to_bits()
        } else {
            note.start_time.to_bits()
        };
        *counts.entry(key).or_default() += 1;
    }
    chart
        .lines
        .iter()
        .map(|line| {
            line.notes
                .iter()
                .map(|note| {
                    let key = if note.start_time == 0.0 {
                        0.0_f64.to_bits()
                    } else {
                        note.start_time.to_bits()
                    };
                    counts.get(&key).copied().unwrap_or_default() > 1
                })
                .collect()
        })
        .collect()
}

/// Iterator returned by [`Renderer::frames`].
pub struct Frames<'a> {
    renderer: &'a Renderer,
    start: f64,
    fps: f64,
    index: usize,
    count: usize,
}

impl<'a> Frames<'a> {
    fn new(renderer: &'a Renderer, start: f64, end: f64, fps: f64) -> Self {
        let valid =
            start.is_finite() && end.is_finite() && fps.is_finite() && fps > 0.0 && end > start;
        let count = if valid {
            ((end - start) * fps).ceil().min(usize::MAX as f64) as usize
        } else {
            0
        };
        Self {
            renderer,
            start,
            fps,
            index: 0,
            count,
        }
    }
}

impl Iterator for Frames<'_> {
    type Item = Frame;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.count {
            return None;
        }
        let time = self.start + self.index as f64 / self.fps;
        self.index += 1;
        Some(self.renderer.render(time))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.count - self.index;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Frames<'_> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_notes_receive_multiple_hints() {
        let chart = Chart::from_pec(
            "0\n\
             bp 0 120\n\
             n1 0 2 -100 1 0\n\
             n3 0 2 100 1 0\n\
             n4 0 3 0 1 0\n",
        )
        .unwrap();
        let hints = calculate_multiple_hints(&chart);
        assert_eq!(hints, vec![vec![true, true, false]]);
    }
}
