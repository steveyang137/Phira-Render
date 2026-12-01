use std::{fs, path::Path};

use serde::Deserialize;
use serde_json::Value;

use crate::{
    chart::{
        BeatTime, BpmChange, Chart, JudgeLine, LineEvents, Note, NoteType, RPE_HEIGHT, RPE_WIDTH,
        ScalarEvent,
    },
    timeline::{BpmTimeline, TimelineError},
};

const DEFAULT_RPE_VERSION: i32 = 160;
const DEFAULT_BPM: f64 = 120.0;
const DEFAULT_TAIL_MS: f64 = 500.0;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("failed to read chart file {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid RPE JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid chart: {0}")]
    InvalidChart(String),
    #[error("invalid chart timeline: {0}")]
    Timeline(#[from] TimelineError),
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
struct RawBeat([i32; 3]);

impl RawBeat {
    fn into_beat_time(self) -> BeatTime {
        BeatTime::new(self.0[0], self.0[1], self.0[2])
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBpmItem {
    #[serde(default)]
    bpm: f64,
    #[serde(default)]
    start_time: RawBeat,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMeta {
    #[serde(default)]
    offset: i64,
    #[serde(
        rename = "RPEVersion",
        default = "default_rpe_version",
        deserialize_with = "deserialize_rpe_version"
    )]
    rpe_version: i32,
    /// RPE stores the song/chart duration in seconds.
    #[serde(default)]
    duration: f64,
}

fn default_rpe_version() -> i32 {
    DEFAULT_RPE_VERSION
}

fn deserialize_rpe_version<'de, D>(deserializer: D) -> Result<i32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .and_then(|value| i32::try_from(value).ok())
            .unwrap_or(DEFAULT_RPE_VERSION),
        Some(Value::String(value)) => value.parse().unwrap_or(DEFAULT_RPE_VERSION),
        _ => DEFAULT_RPE_VERSION,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEvent {
    #[serde(default)]
    easing_type: i32,
    #[serde(default)]
    start: Value,
    #[serde(default)]
    end: Value,
    #[serde(default)]
    start_time: RawBeat,
    #[serde(default)]
    end_time: RawBeat,
    #[serde(default)]
    bezier: u8,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEventLayer {
    #[serde(default, deserialize_with = "nullable_events")]
    alpha_events: Vec<RawEvent>,
    #[serde(default, deserialize_with = "nullable_events")]
    move_x_events: Vec<RawEvent>,
    #[serde(default, deserialize_with = "nullable_events")]
    move_y_events: Vec<RawEvent>,
    #[serde(default, deserialize_with = "nullable_events")]
    rotate_events: Vec<RawEvent>,
    #[serde(default, deserialize_with = "nullable_events")]
    speed_events: Vec<RawEvent>,
}

fn nullable_events<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<RawEvent>, D::Error> {
    Ok(Option::<Vec<RawEvent>>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Default, Deserialize)]
struct RawExtendedEvents {}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNote {
    #[serde(rename = "type", default)]
    kind: u8,
    #[serde(default = "default_above")]
    above: u8,
    #[serde(default)]
    start_time: RawBeat,
    #[serde(default)]
    end_time: RawBeat,
    #[serde(default)]
    position_x: f64,
    #[serde(default)]
    y_offset: f64,
    #[serde(default = "default_alpha")]
    alpha: f64,
    #[serde(default = "default_note_size")]
    size: f64,
    #[serde(default = "default_note_speed")]
    speed: f64,
    #[serde(default)]
    is_fake: u8,
    #[serde(default)]
    visible_time: f64,
}

fn default_above() -> u8 {
    1
}

fn default_alpha() -> f64 {
    255.0
}

fn default_note_size() -> f64 {
    1.0
}

fn default_note_speed() -> f64 {
    1.0
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawJudgeLine {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Texture", default = "default_texture")]
    texture: String,
    #[serde(rename = "father")]
    parent: Option<i32>,
    #[serde(default)]
    rotate_with_father: bool,
    #[serde(default)]
    event_layers: Vec<Option<RawEventLayer>>,
    #[serde(default)]
    extended: Option<RawExtendedEvents>,
    #[serde(default)]
    notes: Option<Vec<RawNote>>,
    #[serde(default)]
    is_cover: u8,
    #[serde(default)]
    z_order: i32,
    #[serde(default)]
    pos_control: Vec<Value>,
    #[serde(default)]
    size_control: Vec<Value>,
    #[serde(default)]
    alpha_control: Vec<Value>,
    #[serde(default)]
    y_control: Vec<Value>,
}

fn default_texture() -> String {
    "line.png".to_string()
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawChart {
    #[serde(rename = "META", default)]
    meta: RawMeta,
    #[serde(rename = "BPMList", default)]
    bpm_list: Vec<RawBpmItem>,
    #[serde(default)]
    judge_line_list: Vec<RawJudgeLine>,
}

pub fn parse_rpe_file(path: impl AsRef<Path>) -> Result<Chart, ParseError> {
    let path = path.as_ref();
    let source = fs::read_to_string(path).map_err(|source| ParseError::Io {
        path: path.display().to_string(),
        source,
    })?;
    parse_rpe_str(&source)
}

pub fn parse_rpe_str(source: &str) -> Result<Chart, ParseError> {
    let raw: RawChart = serde_json::from_str(source)?;

    let mut warnings = Vec::new();
    let bpm = if raw.bpm_list.is_empty() {
        warnings.push(format!(
            "BPMList is missing; using the fallback BPM of {DEFAULT_BPM}"
        ));
        vec![BpmChange {
            beat: 0.0,
            bpm: DEFAULT_BPM,
        }]
    } else {
        raw.bpm_list
            .into_iter()
            .map(|item| BpmChange {
                beat: item.start_time.into_beat_time().beats(),
                bpm: item.bpm,
            })
            .collect()
    };

    let bpm_timeline = BpmTimeline::new(&bpm)?;
    let mut lines = Vec::with_capacity(raw.judge_line_list.len());
    let mut notes = Vec::new();
    let mut duration_ms: f64 = 0.0;

    for (line_id, raw_line) in raw.judge_line_list.into_iter().enumerate() {
        let mut line_warnings = Vec::new();
        if raw_line.texture != "line.png" {
            line_warnings.push(format!(
                "judge line {line_id} uses texture {:?}; the 1-bit renderer draws a plain line",
                raw_line.texture
            ));
        }
        if raw_line.extended.is_some() {
            line_warnings.push(format!(
                "judge line {line_id} has extended events; color/scale/text/GIF/paint events are ignored"
            ));
        }
        if !raw_line.pos_control.is_empty()
            || !raw_line.size_control.is_empty()
            || !raw_line.alpha_control.is_empty()
            || !raw_line.y_control.is_empty()
        {
            line_warnings.push(format!(
                "judge line {line_id} has note control events; controls are ignored in the first renderer"
            ));
        }
        warnings.extend(line_warnings);

        let mut layers = raw_line
            .event_layers
            .iter()
            .flatten()
            .map(|layer| parse_line_layer(&bpm_timeline, layer, line_id, &mut warnings));
        let events = layers.next().unwrap_or_default();
        let additional_layers: Vec<_> = layers.collect();
        for layer in std::iter::once(&events).chain(&additional_layers) {
            for event in layer
                .alpha
                .iter()
                .chain(&layer.move_x)
                .chain(&layer.move_y)
                .chain(&layer.rotate)
                .chain(&layer.speed)
            {
                duration_ms = duration_ms.max(event.end_ms);
            }
        }

        let note_indices_start = notes.len();
        for raw_note in raw_line.notes.unwrap_or_default() {
            let note_type = match raw_note.kind {
                1 => NoteType::Tap,
                2 => NoteType::Hold,
                3 => NoteType::Flick,
                4 => NoteType::Drag,
                kind => {
                    return Err(ParseError::InvalidChart(format!(
                        "judge line {line_id} contains unsupported note type {kind}"
                    )));
                }
            };

            let time_ms = bpm_timeline.beat_time_to_ms(raw_note.start_time.into_beat_time());
            let raw_end_ms = bpm_timeline.beat_time_to_ms(raw_note.end_time.into_beat_time());
            let end_time_ms = if note_type == NoteType::Hold {
                if raw_end_ms < time_ms {
                    warnings.push(format!(
                        "judge line {line_id} has a hold with end before start; clamping its end"
                    ));
                    time_ms
                } else {
                    raw_end_ms
                }
            } else {
                time_ms
            };
            let note_duration_ms = (end_time_ms - time_ms).max(0.0);
            let speed = finite_or(raw_note.speed, 1.0);
            let size = finite_or(raw_note.size, 1.0).max(0.0);
            let alpha = (finite_or(raw_note.alpha, 255.0).clamp(0.0, 255.0) / 255.0) as f32;
            let visible_time_ms = finite_or(raw_note.visible_time, 0.0).max(0.0) * 1000.0;

            duration_ms = duration_ms.max(end_time_ms);

            notes.push(Note {
                line_id,
                time_ms,
                end_time_ms,
                duration_ms: note_duration_ms,
                position_x: (finite_or(raw_note.position_x, 0.0) / (RPE_WIDTH / 2.0)) as f32,
                y_offset: (finite_or(raw_note.y_offset, 0.0) * 2.0 / RPE_HEIGHT * speed) as f32,
                note_type,
                speed: speed as f32,
                size: size as f32,
                alpha,
                visible_time_ms,
                above: raw_note.above != 0,
                fake: raw_note.is_fake != 0,
            });
        }
        let note_indices = (note_indices_start..notes.len()).collect();

        lines.push(JudgeLine {
            id: line_id,
            name: if raw_line.name.is_empty() {
                format!("JudgeLine {line_id}")
            } else {
                raw_line.name
            },
            texture: raw_line.texture,
            parent: raw_line.parent.and_then(|v| usize::try_from(v).ok()),
            rotate_with_parent: raw_line.rotate_with_father,
            is_cover: raw_line.is_cover != 0,
            z_order: raw_line.z_order,
            events,
            additional_layers,
            note_indices,
        });
    }

    if lines.is_empty() {
        return Err(ParseError::InvalidChart(
            "chart has no judgeLineList entries".to_string(),
        ));
    }

    validate_parent_indices(&lines)?;
    // Keep the small post-note tail used by charts without reliable metadata,
    // but do not let it replace the explicit song duration in META.
    let note_and_event_duration_ms = duration_ms + DEFAULT_TAIL_MS;
    let meta_duration_ms = finite_or(raw.meta.duration, 0.0).max(0.0) * 1000.0;
    duration_ms = note_and_event_duration_ms.max(meta_duration_ms - raw.meta.offset as f64);

    Ok(Chart {
        rpe_version: raw.meta.rpe_version,
        offset_ms: raw.meta.offset,
        bpm,
        judge_lines: lines,
        notes,
        duration_ms: duration_ms.max(0.0),
        warnings,
    })
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

fn validate_parent_indices(lines: &[JudgeLine]) -> Result<(), ParseError> {
    for line in lines {
        if let Some(parent) = line.parent
            && parent >= lines.len()
        {
            return Err(ParseError::InvalidChart(format!(
                "judge line {} references missing parent {}",
                line.id, parent
            )));
        }
    }

    for line in lines {
        let mut current = Some(line.id);
        let mut visited = Vec::new();
        while let Some(id) = current {
            if visited.contains(&id) {
                return Err(ParseError::InvalidChart(format!(
                    "judge line parent cycle includes line {id}"
                )));
            }
            visited.push(id);
            current = lines[id].parent;
        }
    }
    Ok(())
}

fn parse_line_layer(
    bpm: &BpmTimeline,
    layer: &RawEventLayer,
    line_id: usize,
    warnings: &mut Vec<String>,
) -> LineEvents {
    let mut convert =
        |events: &[RawEvent], property| convert_events(bpm, events, property, line_id, warnings);
    LineEvents {
        alpha: convert(&layer.alpha_events, "alpha"),
        move_x: convert(&layer.move_x_events, "moveX"),
        move_y: convert(&layer.move_y_events, "moveY"),
        rotate: convert(&layer.rotate_events, "rotate"),
        speed: convert(&layer.speed_events, "speed"),
    }
}

fn convert_events(
    bpm: &BpmTimeline,
    events: &[RawEvent],
    property: &str,
    line_id: usize,
    warnings: &mut Vec<String>,
) -> Vec<ScalarEvent> {
    let mut result = Vec::with_capacity(events.len());
    for event in events {
        let Some(start) = event.start.as_f64() else {
            warnings.push(format!(
                "judge line {line_id} {property} event has a non-scalar start value; ignored"
            ));
            continue;
        };
        let Some(end) = event.end.as_f64() else {
            warnings.push(format!(
                "judge line {line_id} {property} event has a non-scalar end value; ignored"
            ));
            continue;
        };

        let start_ms = bpm.beat_time_to_ms(event.start_time.into_beat_time());
        let end_ms = bpm.beat_time_to_ms(event.end_time.into_beat_time());
        if !start_ms.is_finite() || !end_ms.is_finite() {
            warnings.push(format!(
                "judge line {line_id} {property} event has invalid time; ignored"
            ));
            continue;
        }
        if event.bezier != 0 {
            warnings.push(format!(
                "judge line {line_id} {property} uses a Bezier easing; linear/limited easing fallback is used"
            ));
        }
        result.push(ScalarEvent {
            start_ms,
            end_ms: end_ms.max(start_ms),
            start,
            end,
            easing_type: if event.bezier != 0 || event.easing_type == 0 {
                1
            } else {
                event.easing_type
            },
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHART: &str = r#"
    {
      "META": {"offset": 12, "RPEVersion": "160", "duration": 3.0},
      "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
      "judgeLineList": [{
        "Name": "main",
        "Texture": "line.png",
        "father": -1,
        "isCover": 1,
        "eventLayers": [{
          "moveXEvents": [{"startTime": [0,0,1], "endTime": [4,0,1], "start": 0, "end": 100, "easingType": 1}],
          "speedEvents": [{"startTime": [0,0,1], "endTime": [4,0,1], "start": 1, "end": 1, "easingType": 1}]
        }],
        "notes": [
          {"type": 1, "above": 1, "startTime": [1,0,1], "endTime": [1,0,1], "positionX": -100, "yOffset": 0, "alpha": 255, "size": 1, "speed": 1, "isFake": 0, "visibleTime": 0},
          {"type": 2, "above": 0, "startTime": [2,0,1], "endTime": [4,0,1], "positionX": 200, "yOffset": 0, "alpha": 255, "size": 1, "speed": 1, "isFake": 0, "visibleTime": 0}
        ]
      }]
    }
    "#;

    #[test]
    fn parses_notes_and_normalizes_times() {
        let chart = parse_rpe_str(CHART).unwrap();
        assert_eq!(chart.offset_ms, 12);
        assert_eq!(chart.note_count(), 2);
        assert_eq!(chart.notes[0].note_type, NoteType::Tap);
        assert!((chart.notes[0].time_ms - 500.0).abs() < 1e-6);
        assert!((chart.notes[1].duration_ms - 1000.0).abs() < 1e-6);
        assert!((chart.notes[0].position_x + 100.0 / 675.0).abs() < 1e-6);
        assert!((chart.duration_ms + chart.offset_ms as f64 - 3000.0).abs() < 1e-6);
    }
}
