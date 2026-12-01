use std::cmp::Ordering;

use crate::chart::{BeatTime, BpmChange, Chart, JudgeLine, LineEvents, ScalarEvent};

/// The exact formula used by Phira/prpr for RPE time conversion:
///
/// `seconds += (beat_delta) * 60 / bpm`.
#[derive(Clone, Debug)]
pub struct BpmTimeline {
    segments: Vec<BpmSegment>,
}

#[derive(Clone, Copy, Debug)]
struct BpmSegment {
    beat: f64,
    time_ms: f64,
    bpm: f64,
}

impl BpmTimeline {
    pub fn new(changes: &[BpmChange]) -> Result<Self, TimelineError> {
        if changes.is_empty() {
            return Err(TimelineError::MissingBpm);
        }

        let mut sorted = changes.to_vec();
        sorted.sort_by(|a, b| a.beat.partial_cmp(&b.beat).unwrap_or(Ordering::Equal));

        let mut segments: Vec<BpmSegment> = Vec::with_capacity(sorted.len());
        let mut time_ms = 0.0;
        let mut previous: Option<BpmSegment> = None;

        for change in sorted {
            if !change.beat.is_finite() || !change.bpm.is_finite() || change.bpm <= 0.0 {
                return Err(TimelineError::InvalidBpm {
                    beat: change.beat,
                    bpm: change.bpm,
                });
            }

            if let Some(prev) = previous {
                time_ms += (change.beat - prev.beat) * 60_000.0 / prev.bpm;
            }

            let segment = BpmSegment {
                beat: change.beat,
                time_ms,
                bpm: change.bpm,
            };

            if let Some(last) = segments.last_mut()
                && (last.beat - segment.beat).abs() < f64::EPSILON
            {
                *last = segment;
                previous = Some(segment);
                continue;
            }

            segments.push(segment);
            previous = Some(segment);
        }

        Ok(Self { segments })
    }

    pub fn beat_to_ms(&self, beat: f64) -> f64 {
        let index = self.segment_index_by_beat(beat);
        let segment = self.segments[index];
        segment.time_ms + (beat - segment.beat) * 60_000.0 / segment.bpm
    }

    pub fn time_to_beat(&self, time_ms: f64) -> f64 {
        let index = self.segment_index_by_time(time_ms);
        let segment = self.segments[index];
        segment.beat + (time_ms - segment.time_ms) * segment.bpm / 60_000.0
    }

    pub fn beat_time_to_ms(&self, time: BeatTime) -> f64 {
        self.beat_to_ms(time.beats())
    }

    pub fn changes(&self) -> impl Iterator<Item = (f64, f64, f64)> + '_ {
        self.segments.iter().map(|s| (s.beat, s.time_ms, s.bpm))
    }

    fn segment_index_by_beat(&self, beat: f64) -> usize {
        match self
            .segments
            .binary_search_by(|segment| segment.beat.partial_cmp(&beat).unwrap_or(Ordering::Less))
        {
            Ok(index) => index,
            Err(0) => 0,
            Err(index) => index - 1,
        }
    }

    fn segment_index_by_time(&self, time_ms: f64) -> usize {
        match self.segments.binary_search_by(|segment| {
            segment
                .time_ms
                .partial_cmp(&time_ms)
                .unwrap_or(Ordering::Less)
        }) {
            Ok(index) => index,
            Err(0) => 0,
            Err(index) => index - 1,
        }
    }
}

/// A scalar value sampled from RPE events. Complex easing is deliberately
/// kept small here; the renderer supports the common linear and low-order
/// easing IDs, and falls back to linear for the rest.
#[derive(Clone, Debug)]
pub struct ScalarTimeline {
    default: f64,
    events: Vec<ScalarEvent>,
}

impl ScalarTimeline {
    pub fn new(default: f64, events: &[ScalarEvent]) -> Self {
        let mut events = events.to_vec();
        events.sort_by(|a, b| {
            a.start_ms
                .partial_cmp(&b.start_ms)
                .unwrap_or(Ordering::Equal)
        });
        Self { default, events }
    }

    pub fn value_at(&self, time_ms: f64) -> f64 {
        let next = self.events.partition_point(|e| e.start_ms <= time_ms);
        let Some(event) = next.checked_sub(1).map(|i| &self.events[i]) else {
            return self.default;
        };
        if time_ms >= event.end_ms {
            return event.end;
        }
        let progress = (time_ms - event.start_ms) / (event.end_ms - event.start_ms);
        event.start + (event.end - event.start) * ease(event.easing_type, progress)
    }

    pub fn events(&self) -> &[ScalarEvent] {
        &self.events
    }
}

/// A scalar timeline integrated over time. It is used for RPE speed events,
/// because prpr stores a line's vertical position as `∫ speed(t) dt`.
#[derive(Clone, Debug)]
pub struct IntegratedTimeline {
    scalar: ScalarTimeline,
    // Accumulated area at each start, measured from the first event.
    prefix: Vec<f64>,
    at_zero: f64,
}

impl IntegratedTimeline {
    pub fn new(default: f64, events: &[ScalarEvent]) -> Self {
        let scalar = ScalarTimeline::new(default, events);
        let mut prefix = Vec::with_capacity(events.len());
        let mut area = 0.0;
        for (i, event) in scalar.events.iter().enumerate() {
            prefix.push(area);
            if let Some(next) = scalar.events.get(i + 1) {
                area += event_area(event, next.start_ms);
            }
        }
        let mut result = Self {
            scalar,
            prefix,
            at_zero: 0.0,
        };
        result.at_zero = result.primitive(0.0);
        result
    }

    pub fn value_at(&self, time_ms: f64) -> f64 {
        self.scalar.value_at(time_ms)
    }

    fn primitive(&self, time_ms: f64) -> f64 {
        let events = self.scalar.events();
        let next = events.partition_point(|e| e.start_ms <= time_ms);
        if next == 0 {
            let origin = events.first().map_or(0.0, |e| e.start_ms);
            return (time_ms - origin) * self.scalar.default / 1000.0;
        }
        self.prefix[next - 1] + event_area(&events[next - 1], time_ms)
    }

    pub fn integral_from_zero(&self, time_ms: f64) -> f64 {
        self.primitive(time_ms) - self.at_zero
    }
}

// Integrate only this event's curve, then hold its end speed in the gap.
// The next event's initial speed must never affect the preceding interval.
fn event_area(event: &ScalarEvent, until: f64) -> f64 {
    let duration = event.end_ms - event.start_ms;
    let elapsed = until - event.start_ms;
    if duration <= 0.0 {
        return elapsed * event.end / 1000.0;
    }
    let t = (elapsed / duration).clamp(0.0, 1.0);
    use std::f64::consts::{FRAC_PI_2, PI};
    let eased_area = match event.easing_type {
        2 => (1.0 - (t * FRAC_PI_2).cos()) / FRAC_PI_2,
        3 => t - (t * FRAC_PI_2).sin() / FRAC_PI_2,
        4 => t * t - t.powi(3) / 3.0,
        5 => t.powi(3) / 3.0,
        6 => (t - (t * PI).sin() / PI) * 0.5,
        7 if t < 0.5 => 2.0 * t.powi(3) / 3.0,
        7 => t - 0.5 + 2.0 * (1.0 - t).powi(3) / 3.0,
        _ => t * t * 0.5,
    };
    (duration * (event.start * t + (event.end - event.start) * eased_area)
        + (elapsed - duration).max(0.0) * event.end)
        / 1000.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JudgeLineState {
    pub x: f64,
    pub y: f64,
    pub rotation_deg: f64,
    pub alpha: f64,
    pub speed: f64,
    pub height: f64,
}

impl JudgeLineState {
    pub fn from_events(events: &LineEvents, time_ms: f64) -> Self {
        LineRuntime::from_layers(std::iter::once(events)).state_at(time_ms)
    }
}

pub(crate) struct LineRuntime {
    move_x: Vec<ScalarTimeline>,
    move_y: Vec<ScalarTimeline>,
    rotate: Vec<ScalarTimeline>,
    alpha: Vec<ScalarTimeline>,
    speed: Vec<IntegratedTimeline>,
}

impl LineRuntime {
    pub(crate) fn new(line: &JudgeLine) -> Self {
        Self::from_layers(line.layers())
    }

    fn from_layers<'a>(layers: impl Iterator<Item = &'a LineEvents> + Clone) -> Self {
        let property = |select: fn(&LineEvents) -> &[ScalarEvent]| {
            layers
                .clone()
                .map(select)
                .filter(|es| !es.is_empty())
                .map(|es| ScalarTimeline::new(0.0, es))
                .collect()
        };
        Self {
            move_x: property(|e| &e.move_x),
            move_y: property(|e| &e.move_y),
            rotate: property(|e| &e.rotate),
            alpha: property(|e| &e.alpha),
            speed: layers
                .filter(|e| !e.speed.is_empty())
                .map(|e| IntegratedTimeline::new(0.0, &e.speed))
                .collect(),
        }
    }

    pub(crate) fn state_at(&self, time_ms: f64) -> JudgeLineState {
        let sum = |v: &[ScalarTimeline]| v.iter().map(|s| s.value_at(time_ms)).sum::<f64>();
        JudgeLineState {
            x: sum(&self.move_x) / 675.0,
            y: sum(&self.move_y) / 450.0,
            rotation_deg: -sum(&self.rotate),
            alpha: if self.alpha.is_empty() {
                1.0
            } else {
                sum(&self.alpha) / 255.0
            },
            speed: if self.speed.is_empty() {
                1.0
            } else {
                self.speed.iter().map(|s| s.value_at(time_ms)).sum()
            },
            height: self.height_at(time_ms),
        }
    }

    pub(crate) fn height_at(&self, time_ms: f64) -> f64 {
        let area = if self.speed.is_empty() {
            time_ms / 1000.0
        } else {
            self.speed
                .iter()
                .map(|s| s.integral_from_zero(time_ms))
                .sum()
        };
        area * (10.0 / 45.0 / 0.83175)
    }
}

/// A reusable chart timeline. It owns no mutable playback state, so it is
/// safe to use for repeated frame sampling.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub bpm: BpmTimeline,
}

impl Timeline {
    pub fn from_chart(chart: &Chart) -> Result<Self, TimelineError> {
        Ok(Self {
            bpm: BpmTimeline::new(&chart.bpm)?,
        })
    }

    pub fn chart_time_ms(&self, song_time_ms: f64, offset_ms: i64) -> f64 {
        song_time_ms - offset_ms as f64
    }

    pub fn beat_to_ms(&self, beat: f64) -> f64 {
        self.bpm.beat_to_ms(beat)
    }

    pub fn ms_to_beat(&self, time_ms: f64) -> f64 {
        self.bpm.time_to_beat(time_ms)
    }

    pub fn line_state(&self, line: &JudgeLine, chart_time_ms: f64) -> JudgeLineState {
        LineRuntime::new(line).state_at(chart_time_ms)
    }

    pub fn line_height(&self, line: &JudgeLine, chart_time_ms: f64) -> f64 {
        self.line_state(line, chart_time_ms).height
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TimelineError {
    #[error("RPE chart has no BPMList")]
    MissingBpm,
    #[error("invalid BPM {bpm} at beat {beat}")]
    InvalidBpm { beat: f64, bpm: f64 },
}

fn ease(easing_type: i32, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match easing_type {
        0 | 1 => t,
        2 => (t * std::f64::consts::FRAC_PI_2).sin(), // out sine
        3 => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(), // in sine
        4 => 1.0 - (1.0 - t) * (1.0 - t),             // out quad
        5 => t * t,                                   // in quad
        6 => -(std::f64::consts::PI * t).cos() / 2.0 + 0.5, // in-out sine
        7 => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
            }
        }
        _ => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bpm_changes_are_piecewise_in_milliseconds() {
        let timeline = BpmTimeline::new(&[
            BpmChange {
                beat: 0.0,
                bpm: 120.0,
            },
            BpmChange {
                beat: 4.0,
                bpm: 60.0,
            },
        ])
        .unwrap();

        assert!((timeline.beat_to_ms(2.0) - 1_000.0).abs() < 1e-6);
        assert!((timeline.beat_to_ms(4.0) - 2_000.0).abs() < 1e-6);
        assert!((timeline.beat_to_ms(5.0) - 3_000.0).abs() < 1e-6);
        assert!((timeline.time_to_beat(3_000.0) - 5.0).abs() < 1e-6);
    }

    #[test]
    fn speed_integral_is_continuous_across_steps_and_signed_around_zero() {
        let step = |start_ms, end_ms, start, end| ScalarEvent {
            start_ms,
            end_ms,
            start,
            end,
            easing_type: 1,
        };
        let track = IntegratedTimeline::new(
            0.0,
            &[
                step(-1000.0, 0.0, 2.0, 2.0),
                step(0.0, 1000.0, 0.0, 0.0),
                step(2000.0, 3000.0, 10.0, 20.0),
            ],
        );
        assert_eq!(track.integral_from_zero(-500.0), -1.0);
        assert_eq!(track.integral_from_zero(1999.0), 0.0);
        assert_eq!(track.integral_from_zero(2000.0), 0.0);
        assert_eq!(track.integral_from_zero(2500.0), 6.25);
        assert_eq!(track.integral_from_zero(4000.0), 35.0);
    }

    #[test]
    fn scalar_event_interpolates() {
        let timeline = ScalarTimeline::new(
            0.0,
            &[ScalarEvent {
                start_ms: 0.0,
                end_ms: 1_000.0,
                start: 0.0,
                end: 100.0,
                easing_type: 1,
            }],
        );
        assert!((timeline.value_at(500.0) - 50.0).abs() < 1e-6);
    }
}
