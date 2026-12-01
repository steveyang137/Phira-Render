//! Beat/second conversion and animation interpolation.

use crate::chart::{JudgeLineEvents, ScalarEvent};

/// A tempo change expressed in beats per minute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BpmPoint {
    pub beat: f64,
    pub bpm: f64,
}

impl BpmPoint {
    #[must_use]
    pub const fn new(beat: f64, bpm: f64) -> Self {
        Self { beat, bpm }
    }
}

/// A sorted tempo map.  RPE timestamps are beat triples, while PGR uses a
/// line-local tick representation; both are converted to seconds before they
/// reach the renderer.
#[derive(Clone, Debug)]
pub struct TempoMap {
    points: Vec<TempoSegment>,
}

#[derive(Clone, Copy, Debug)]
struct TempoSegment {
    beat: f64,
    time: f64,
    bpm: f64,
}

impl TempoMap {
    /// Builds a tempo map.  Empty or invalid maps fall back to 120 BPM.
    #[must_use]
    pub fn new(mut points: Vec<BpmPoint>) -> Self {
        points.retain(|point| point.beat.is_finite() && point.bpm.is_finite() && point.bpm > 0.0);
        points.sort_by(|a, b| a.beat.total_cmp(&b.beat));

        let mut segments = Vec::with_capacity(points.len().max(1));
        if points.is_empty() {
            segments.push(TempoSegment {
                beat: 0.0,
                time: 0.0,
                bpm: 120.0,
            });
        } else {
            let mut time = 0.0;
            let mut previous_beat = points[0].beat;
            let mut previous_bpm = points[0].bpm;
            for (index, point) in points.into_iter().enumerate() {
                if index != 0 {
                    time += (point.beat - previous_beat) * 60.0 / previous_bpm;
                    previous_beat = point.beat;
                    previous_bpm = point.bpm;
                }
                segments.push(TempoSegment {
                    beat: point.beat,
                    time,
                    bpm: point.bpm,
                });
            }
        }
        Self { points: segments }
    }

    /// Returns the beat coordinate as seconds from the first tempo point.
    #[must_use]
    pub fn beat_to_seconds(&self, beat: f64) -> f64 {
        let index = self.segment_for_beat(beat);
        let segment = self.points[index];
        segment.time + (beat - segment.beat) * 60.0 / segment.bpm
    }

    /// Returns the beat coordinate for a chart-relative time in seconds.
    #[must_use]
    pub fn seconds_to_beat(&self, seconds: f64) -> f64 {
        let index = self.segment_for_time(seconds);
        let segment = self.points[index];
        segment.beat + (seconds - segment.time) * segment.bpm / 60.0
    }

    /// Returns the tempo points after normalization.
    #[must_use]
    pub fn points(&self) -> Vec<BpmPoint> {
        self.points
            .iter()
            .map(|segment| BpmPoint::new(segment.beat, segment.bpm))
            .collect()
    }

    fn segment_for_beat(&self, beat: f64) -> usize {
        self.points
            .partition_point(|segment| segment.beat <= beat)
            .saturating_sub(1)
    }

    fn segment_for_time(&self, time: f64) -> usize {
        self.points
            .partition_point(|segment| segment.time <= time)
            .saturating_sub(1)
    }
}

/// Evaluates a scalar event list at a chart-relative time in seconds.
pub(crate) fn evaluate(events: &[ScalarEvent], time: f64, default: f64) -> f64 {
    if events.is_empty() || !time.is_finite() {
        return default;
    }

    let mut value = default;
    for event in events {
        if time < event.start_time {
            break;
        }
        value = event.end;
        if time <= event.end_time {
            let span = event.end_time - event.start_time;
            if span <= f64::EPSILON {
                return event.end;
            }
            let progress = ((time - event.start_time) / span).clamp(0.0, 1.0);
            return event.start + (event.end - event.start) * event.eased(progress);
        }
    }
    value
}

/// Integrates a line's speed animation into the distance used by notes.
///
/// The RPE player uses a normalized speed scale.  A short Simpson integration
/// per event interval is accurate enough for the integer-pixel output and
/// also handles easing and negative speed values without a special case.
pub(crate) fn speed_height_at(
    events: &[ScalarEvent],
    time: f64,
    speed_factor: f64,
    default_speed: f64,
) -> f64 {
    if !time.is_finite() || time <= 0.0 {
        return 0.0;
    }

    let mut boundaries = Vec::with_capacity(events.len() + 2);
    boundaries.push(0.0);
    for event in events {
        if event.start_time > 0.0 && event.start_time < time {
            boundaries.push(event.start_time);
        }
        if event.end_time > 0.0 && event.end_time < time {
            boundaries.push(event.end_time);
        }
    }
    boundaries.push(time);
    boundaries.sort_by(|a, b| a.total_cmp(b));
    boundaries.dedup_by(|a, b| (*a - *b).abs() < 1e-9);

    let mut integral = 0.0;
    for pair in boundaries.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if end <= start {
            continue;
        }
        let middle = (start + end) * 0.5;
        let f0 = evaluate(events, start, default_speed);
        let f1 = evaluate(events, middle, default_speed);
        let f2 = evaluate(events, end, default_speed);
        integral += (end - start) * (f0 + 4.0 * f1 + f2) / 6.0;
    }
    integral * speed_factor
}

/// Integrates RPE speed layers independently and adds their heights, matching
/// `AnimFloat::chain` in Phira. Other chart formats use the flat event list.
pub(crate) fn speed_height_at_layers(
    events: &JudgeLineEvents,
    time: f64,
    speed_factor: f64,
    default_speed: f64,
) -> f64 {
    if events.layers.is_empty() {
        return speed_height_at(&events.speed, time, speed_factor, default_speed);
    }

    let mut found = false;
    let height = events
        .layers
        .iter()
        .filter(|layer| !layer.speed.is_empty())
        .map(|layer| {
            found = true;
            speed_height_at(&layer.speed, time, speed_factor, 0.0)
        })
        .sum::<f64>();
    if found {
        height
    } else {
        speed_height_at(&events.speed, time, speed_factor, default_speed)
    }
}

/// Applies the easing code used by RPE event data.
pub(crate) fn easing_value(event: &ScalarEvent, progress: f64) -> f64 {
    let progress = progress.clamp(0.0, 1.0);
    if event.bezier != 0 {
        return cubic_bezier_y_for_x(progress, event.bezier_points);
    }

    // RPE selects the segment [left, right] of the easing curve and then
    // normalizes that segment back to [0, 1]. Linear events ignore the range,
    // matching Phira's ClampedTween handling.
    if event.easing_type > 1 && event.easing_left < event.easing_right {
        let left = event.easing_left.clamp(0.0, 1.0);
        let right = event.easing_right.clamp(0.0, 1.0);
        if right - left > f64::EPSILON {
            let start = easing_type(event.easing_type, left);
            let end = easing_type(event.easing_type, right);
            if (end - start).abs() > f64::EPSILON {
                let x = left + (right - left) * progress;
                return (easing_type(event.easing_type, x) - start) / (end - start);
            }
        }
    }
    easing_type(event.easing_type, progress)
}

fn easing_type(kind: i32, t: f64) -> f64 {
    match kind {
        0..=1 => t,
        2 => (t * std::f64::consts::FRAC_PI_2).sin(), // sine out
        3 => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(), // sine in
        4 => 1.0 - (1.0 - t).powi(2),                 // quad out
        5 => t.powi(2),                               // quad in
        6 => (1.0 - (std::f64::consts::PI * t).cos()) * 0.5,
        7 => {
            if t < 0.5 {
                2.0 * t.powi(2)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
            }
        }
        8 => 1.0 - (1.0 - t).powi(3),
        9 => t.powi(3),
        10 => 1.0 - (1.0 - t).powi(4),
        11 => t.powi(4),
        12 => {
            if t < 0.5 {
                4.0 * t.powi(3)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
            }
        }
        13 => {
            if t < 0.5 {
                8.0 * t.powi(4)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(4) * 0.5
            }
        }
        14 => 1.0 - (1.0 - t).powi(5),
        15 => t.powi(5),
        16 => 1.0 - 2.0_f64.powf(-10.0 * t),
        17 => 2.0_f64.powf(10.0 * t - 10.0),
        18 => (1.0 - (1.0 - t).powi(2)).sqrt(),
        19 => 1.0 - (1.0 - t.powi(2)).sqrt(),
        20 => {
            let c = 1.70158;
            1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
        }
        21 => {
            let c = 1.70158;
            (c + 1.0) * t.powi(3) - c * t.powi(2)
        }
        22 => {
            if t < 0.5 {
                (1.0 - (1.0 - (2.0 * t).powi(2)).sqrt()) * 0.5
            } else {
                ((1.0 - (-(2.0 * t - 2.0)).powi(2)).sqrt() + 1.0) * 0.5
            }
        }
        23 => {
            let c = 1.70158 * 1.525;
            if t < 0.5 {
                ((2.0 * t).powi(2) * ((c + 1.0) * 2.0 * t - c)) * 0.5
            } else {
                ((2.0 * t - 2.0).powi(2) * ((c + 1.0) * (t * 2.0 - 2.0) + c) + 2.0) * 0.5
            }
        }
        26 => bounce_out(t),
        27 => 1.0 - bounce_out(1.0 - t),
        28 => {
            if t < 0.5 {
                (1.0 - bounce_out(1.0 - 2.0 * t)) * 0.5
            } else {
                (1.0 + bounce_out(2.0 * t - 1.0)) * 0.5
            }
        }
        24 => elastic_out(t),
        25 => 1.0 - elastic_out(1.0 - t),
        29 => {
            if t == 0.0 || t == 1.0 {
                t
            } else if t < 0.5 {
                -(2.0_f64.powf(20.0 * t - 10.0) * (20.0 * t - 11.125).sin()) * 0.5
            } else {
                2.0_f64.powf(-20.0 * t + 10.0) * (20.0 * t - 11.125).sin() * 0.5 + 1.0
            }
        }
        _ => t,
    }
}

fn elastic_out(t: f64) -> f64 {
    if t == 0.0 || t == 1.0 {
        t
    } else {
        2.0_f64.powf(-10.0 * t) * ((t * 10.0 - 0.75) * (2.0 * std::f64::consts::PI / 3.0)).sin()
            + 1.0
    }
}

fn bounce_out(t: f64) -> f64 {
    const N1: f64 = 7.5625;
    const D1: f64 = 2.75;
    if t < 1.0 / D1 {
        N1 * t * t
    } else if t < 2.0 / D1 {
        let t = t - 1.5 / D1;
        N1 * t * t + 0.75
    } else if t < 2.5 / D1 {
        let t = t - 2.25 / D1;
        N1 * t * t + 0.9375
    } else {
        let t = t - 2.625 / D1;
        N1 * t * t + 0.984375
    }
}

fn cubic_bezier_y_for_x(x: f64, points: [f64; 4]) -> f64 {
    let (x1, y1, x2, y2) = (points[0], points[1], points[2], points[3]);
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..24 {
        let t = (low + high) * 0.5;
        if cubic(t, x1, x2) < x {
            low = t;
        } else {
            high = t;
        }
    }
    cubic((low + high) * 0.5, y1, y2)
}

fn cubic(t: f64, p1: f64, p2: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t.powi(3)
}

impl ScalarEvent {
    pub(crate) fn eased(&self, progress: f64) -> f64 {
        easing_value(self, progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpe_easing_type_five_is_quad_in() {
        let event = ScalarEvent {
            easing_type: 5,
            ..ScalarEvent::seconds(0.0, 1.0, 0.0, 1.0)
        };
        assert!((event.eased(0.5) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn rpe_easing_range_selects_and_normalizes_curve_segment() {
        let event = ScalarEvent {
            easing_type: 5,
            easing_left: 0.25,
            easing_right: 0.75,
            ..ScalarEvent::seconds(0.0, 1.0, 0.0, 1.0)
        };
        assert!((event.eased(0.5) - 0.375).abs() < 1e-9);
    }
}
