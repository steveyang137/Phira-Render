use super::RenderOptions;
use crate::{
    chart::{Chart, JudgeLine, RPE_HEIGHT, RPE_WIDTH},
    frame::Frame,
    timeline::{evaluate, speed_height_at_layers},
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn offset(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }

    pub fn scaled(self, scale: f64) -> Self {
        Self {
            x: self.x * scale,
            y: self.y * scale,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct LineState {
    pub position: Point,
    pub angle: f64,
    pub tangent: Point,
    pub normal: Point,
    pub alpha: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub height: f64,
}

pub(super) fn calculate_states(
    chart: &Chart,
    width: usize,
    height: usize,
    time: f64,
) -> Vec<LineState> {
    let mut states = vec![None; chart.lines.len()];
    let mut visiting = vec![false; chart.lines.len()];
    for id in 0..chart.lines.len() {
        resolve_state(id, chart, width, height, time, &mut states, &mut visiting);
    }
    states.into_iter().map(Option::unwrap_or_default).collect()
}

fn resolve_state(
    id: usize,
    chart: &Chart,
    width: usize,
    height: usize,
    time: f64,
    states: &mut [Option<LineState>],
    visiting: &mut [bool],
) -> LineState {
    if let Some(state) = states[id] {
        return state;
    }
    if visiting[id] {
        return LineState::default();
    }
    visiting[id] = true;

    let line = &chart.lines[id];
    let local = Point {
        x: evaluate_layers(
            &line.events,
            time,
            |layer| &layer.move_x,
            &line.events.move_x,
            0.0,
        ) * width as f64
            / RPE_WIDTH,
        y: -evaluate_layers(
            &line.events,
            time,
            |layer| &layer.move_y,
            &line.events.move_y,
            0.0,
        ) * height as f64
            / RPE_HEIGHT,
    };
    let own_angle = -evaluate_layers(
        &line.events,
        time,
        |layer| &layer.rotate,
        &line.events.rotate,
        0.0,
    )
    .to_radians();
    let own_scale_x = evaluate(&line.events.scale_x, time, 1.0)
        .abs()
        .clamp(0.01, 8.0);
    let own_scale_y = evaluate(&line.events.scale_y, time, 1.0)
        .abs()
        .clamp(0.01, 8.0);

    let (position, angle, scale_x, scale_y, parent_alpha) = if let Some(parent_id) = line.parent {
        let parent = resolve_state(parent_id, chart, width, height, time, states, visiting);
        let local = Point {
            x: local.x * parent.scale_x,
            y: local.y * parent.scale_y,
        };
        let position = parent.position.offset(rotate(local, parent.angle));
        let angle = own_angle
            + if line.rotate_with_parent {
                parent.angle
            } else {
                0.0
            };
        (
            position,
            angle,
            own_scale_x * parent.scale_x,
            own_scale_y * parent.scale_y,
            parent.alpha,
        )
    } else {
        (
            Point {
                x: width as f64 * 0.5 + local.x,
                y: height as f64 * 0.5 + local.y,
            },
            own_angle,
            own_scale_x,
            own_scale_y,
            1.0,
        )
    };

    let raw_alpha = evaluate_layers(
        &line.events,
        time,
        |layer| &layer.alpha,
        &line.events.alpha,
        255.0,
    );
    let alpha = if raw_alpha > 1.0 {
        raw_alpha / 255.0
    } else {
        raw_alpha
    }
    .clamp(0.0, 1.0)
        * parent_alpha;
    let tangent = Point {
        x: angle.cos(),
        y: angle.sin(),
    };
    let normal = Point {
        x: -tangent.y,
        y: tangent.x,
    };
    let state = LineState {
        position,
        angle,
        tangent,
        normal,
        alpha,
        scale_x,
        scale_y,
        height: speed_height_at_layers(&line.events, time, line.speed_factor, line.default_speed),
    };
    visiting[id] = false;
    states[id] = Some(state);
    state
}

fn evaluate_layers<'a>(
    events: &'a crate::chart::JudgeLineEvents,
    time: f64,
    select: impl Fn(&'a crate::chart::JudgeLineEventLayer) -> &'a [crate::chart::ScalarEvent],
    flat: &[crate::chart::ScalarEvent],
    flat_default: f64,
) -> f64 {
    if events.layers.is_empty() {
        return evaluate(flat, time, flat_default);
    }

    events
        .layers
        .iter()
        .map(select)
        .filter(|layer_events| !layer_events.is_empty())
        .map(|layer_events| evaluate(layer_events, time, 0.0))
        .sum()
}

pub(super) fn draw_judge_line(
    frame: &mut Frame,
    line: &JudgeLine,
    state: LineState,
    options: &RenderOptions,
) {
    // A binary display cannot represent partial brightness. Preserve every
    // non-zero line and encode its alpha as thickness instead: faint lines
    // are one physical pixel wide, while opaque lines use the configured
    // thickness. This also keeps alpha-animated lines continuous.
    if state.alpha <= f64::EPSILON {
        return;
    }
    // Phira draws a normal line from `-lineLength` to `lineLength` in a
    // coordinate system whose viewport width is 2. Convert that half-length
    // to pixels, then let `draw_segment` clip it against the output frame.
    let half_length = frame.width as f64 * 0.5 * options.line_length.max(0.0) * state.scale_x;
    let start = state.position.offset(state.tangent.scaled(-half_length));
    let end = state.position.offset(state.tangent.scaled(half_length));
    let maximum_thickness = (options.line_thickness * state.scale_y).max(1.0);
    let thickness = 1.0 + (maximum_thickness - 1.0) * state.alpha;
    let radius = thickness * 0.5;
    draw_segment(frame, start, end, radius);

    // A cover line is still geometry in a binary frame.  Its flag affects
    // texture compositing in Phira, which is deliberately outside this crate.
    let _ = line.is_cover;
}

pub(super) fn rotate(point: Point, angle: f64) -> Point {
    let (sin, cos) = angle.sin_cos();
    Point {
        x: point.x * cos - point.y * sin,
        y: point.x * sin + point.y * cos,
    }
}

pub(super) fn draw_segment(frame: &mut Frame, mut start: Point, mut end: Point, radius: f64) {
    if !clip_segment(frame, &mut start, &mut end, radius.ceil()) {
        return;
    }
    let distance = (end.x - start.x).hypot(end.y - start.y);
    let steps = distance.ceil().max(1.0) as usize;
    for step in 0..=steps {
        let progress = step as f64 / steps as f64;
        let point = Point {
            x: start.x + (end.x - start.x) * progress,
            y: start.y + (end.y - start.y) * progress,
        };
        draw_disc(frame, point, radius);
    }
}

pub(super) fn draw_disc(frame: &mut Frame, center: Point, radius: f64) {
    let radius = radius.max(0.5);
    let extent = radius.ceil() as isize;
    let center_x = center.x.round() as isize;
    let center_y = center.y.round() as isize;
    let limit = (radius + 0.35).powi(2);
    for y in -extent..=extent {
        for x in -extent..=extent {
            if (x as f64).powi(2) + (y as f64).powi(2) <= limit {
                frame.set(center_x + x, center_y + y, true);
            }
        }
    }
}

fn clip_segment(frame: &Frame, start: &mut Point, end: &mut Point, margin: f64) -> bool {
    let min_x = -margin;
    let min_y = -margin;
    let max_x = frame.width.saturating_sub(1) as f64 + margin;
    let max_y = frame.height.saturating_sub(1) as f64 + margin;
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let mut low: f64 = 0.0;
    let mut high: f64 = 1.0;

    for (p, q) in [
        (-dx, start.x - min_x),
        (dx, max_x - start.x),
        (-dy, start.y - min_y),
        (dy, max_y - start.y),
    ] {
        if p.abs() <= f64::EPSILON {
            if q < 0.0 {
                return false;
            }
            continue;
        }
        let ratio = q / p;
        if p < 0.0 {
            low = low.max(ratio);
        } else {
            high = high.min(ratio);
        }
        if low > high {
            return false;
        }
    }

    let original = *start;
    *start = Point {
        x: original.x + dx * low,
        y: original.y + dy * low,
    };
    *end = Point {
        x: original.x + dx * high,
        y: original.y + dy * high,
    };
    true
}

impl Default for LineState {
    fn default() -> Self {
        Self {
            position: Point::default(),
            angle: 0.0,
            tangent: Point { x: 1.0, y: 0.0 },
            normal: Point { x: 0.0, y: 1.0 },
            alpha: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            height: 0.0,
        }
    }
}
