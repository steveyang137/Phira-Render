//! Beat/second conversion and animation interpolation.

use crate::chart::ScalarEvent;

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

/// Applies the easing code used by RPE event data.
pub(crate) fn easing_value(event: &ScalarEvent, progress: f64) -> f64 {
    let progress = progress.clamp(0.0, 1.0);
    let base = if event.bezier != 0 {
        cubic_bezier_y_for_x(progress, event.bezier_points)
    } else {
        easing_type(event.easing_type, progress)
    };

    // RPE's left/right fields clamp the active part of an easing curve.  This
    // formulation also behaves sensibly for malformed ranges.
    if event.easing_left < event.easing_right {
        let left = event.easing_left.clamp(0.0, 1.0);
        let right = event.easing_right.clamp(0.0, 1.0);
        if right - left > f64::EPSILON {
            return ((base - left) / (right - left)).clamp(0.0, 1.0);
        }
    }
    base
}

fn easing_type(kind: i32, t: f64) -> f64 {
    match kind {
        0..=2 => t,
        3 => (t * std::f64::consts::FRAC_PI_2).sin(), // sine out
        4 => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(), // sine in
        5 => 1.0 - (1.0 - t).powi(2),                 // quad out
        6 => t.powi(2),                               // quad in
        7 => (1.0 - (std::f64::consts::PI * t).cos()) * 0.5,
        8 => {
            if t < 0.5 {
                2.0 * t.powi(2)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
            }
        }
        9 => 1.0 - (1.0 - t).powi(3),
        10 => t.powi(3),
        11 => 1.0 - (1.0 - t).powi(4),
        12 => t.powi(4),
        13 => {
            if t < 0.5 {
                4.0 * t.powi(3)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
            }
        }
        14 => {
            if t < 0.5 {
                8.0 * t.powi(4)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(4) * 0.5
            }
        }
        15 => 1.0 - (1.0 - t).powi(5),
        16 => t.powi(5),
        17 => {
            if t == 1.0 {
                1.0
            } else {
                1.0 - 2.0_f64.powf(-10.0 * t)
            }
        }
        18 => {
            if t == 0.0 {
                0.0
            } else {
                2.0_f64.powf(10.0 * t - 10.0)
            }
        }
        19 => (1.0 - (1.0 - t).powi(2)).sqrt(),
        20 => 1.0 - (1.0 - t.powi(2)).sqrt(),
        21 => {
            let c = 1.70158;
            1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
        }
        22 => {
            let c = 1.70158;
            (c + 1.0) * t.powi(3) - c * t.powi(2)
        }
        23 => {
            if t < 0.5 {
                (1.0 - (1.0 - (2.0 * t).powi(2)).sqrt()) * 0.5
            } else {
                ((1.0 - (-(2.0 * t - 2.0)).powi(2)).sqrt() + 1.0) * 0.5
            }
        }
        24 => {
            let c = 1.70158 * 1.525;
            if t < 0.5 {
                ((2.0 * t).powi(2) * ((c + 1.0) * 2.0 * t - c)) * 0.5
            } else {
                ((2.0 * t - 2.0).powi(2) * ((c + 1.0) * (t * 2.0 - 2.0) + c) + 2.0) * 0.5
            }
        }
        27 => bounce_out(t),
        28 => 1.0 - bounce_out(1.0 - t),
        29 => {
            if t < 0.5 {
                (1.0 - bounce_out(1.0 - 2.0 * t)) * 0.5
            } else {
                (1.0 + bounce_out(2.0 * t - 1.0)) * 0.5
            }
        }
        25 => elastic_out(t),
        26 => 1.0 - elastic_out(1.0 - t),
        30 => {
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
