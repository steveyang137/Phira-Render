//! PEZ, RPE JSON, and native Phigros JSON loading.

use super::{
    Chart, ChartFormat, ChartMetadata, JudgeLine, JudgeLineEventLayer, JudgeLineEvents, Note,
    NoteType, RPE_HEIGHT, RPE_HEIGHT_RATIO, RPE_WIDTH, ScalarEvent,
};
use crate::timeline::{BpmPoint, TempoMap, speed_height_at, speed_height_at_layers};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::{
    error::Error,
    fmt, fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    str::FromStr,
};
use zip::ZipArchive;

const RPE_SPEED_FACTOR: f64 = 10.0 / 45.0 / RPE_HEIGHT_RATIO;

pub type Result<T> = std::result::Result<T, ChartError>;

/// Errors returned while loading or normalizing a chart.
#[derive(Debug)]
pub enum ChartError {
    Io(std::io::Error),
    Zip(zip::result::ZipError),
    Json(serde_json::Error),
    UnsupportedFormat(String),
    InvalidChart(String),
}

impl fmt::Display for ChartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "failed to read chart: {error}"),
            Self::Zip(error) => write!(formatter, "failed to read PEZ archive: {error}"),
            Self::Json(error) => write!(formatter, "failed to parse chart JSON: {error}"),
            Self::UnsupportedFormat(message) => {
                write!(formatter, "unsupported chart format: {message}")
            }
            Self::InvalidChart(message) => write!(formatter, "invalid chart: {message}"),
        }
    }
}

impl Error for ChartError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Zip(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::UnsupportedFormat(_) | Self::InvalidChart(_) => None,
        }
    }
}

impl From<std::io::Error> for ChartError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<zip::result::ZipError> for ChartError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Zip(error)
    }
}

impl From<serde_json::Error> for ChartError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl Chart {
    /// Loads a raw JSON chart, a `.pez`/`.zip` bundle, or an extracted chart
    /// directory containing `info.txt` and the referenced JSON file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if path.is_dir() {
            return load_directory(path);
        }
        Self::from_bytes(&fs::read(path)?)
    }

    /// Loads either a PEZ archive or UTF-8 chart JSON from memory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
            return load_archive(bytes);
        }
        let source = std::str::from_utf8(bytes).map_err(|error| {
            ChartError::InvalidChart(format!("chart text is not valid UTF-8: {error}"))
        })?;
        let trimmed = source.trim_start_matches('\u{feff}').trim_start();
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            Self::from_json(source)
        } else {
            Self::from_pec(source)
        }
    }

    /// Parses RPE or native Phigros JSON.
    pub fn from_json(source: &str) -> Result<Self> {
        let source = source.trim_start_matches('\u{feff}').trim();
        let value: Value = serde_json::from_str(source)?;
        if value.get("BPMList").is_some() || value.get("META").is_some() {
            parse_rpe(value)
        } else if value.get("formatVersion").is_some() {
            parse_pgr(value)
        } else {
            Err(ChartError::UnsupportedFormat(
                "expected RPE fields `BPMList`/`META` or PGR field `formatVersion`".into(),
            ))
        }
    }

    /// Parses a PhiEdit/PEC text chart.
    pub fn from_pec(source: &str) -> Result<Self> {
        parse_pec(source.trim_start_matches('\u{feff}'))
    }
}

fn load_directory(path: &Path) -> Result<Chart> {
    let preferred = ["info.txt", "info.yml", "info.yaml"]
        .iter()
        .find_map(|name| fs::read_to_string(path.join(name)).ok())
        .and_then(|info| chart_name_from_info(&info));

    if let Some(name) = preferred {
        let chart_path = path.join(name);
        if chart_path.is_file() {
            return Chart::from_bytes(&fs::read(chart_path)?);
        }
    }

    let mut candidates = fs::read_dir(path)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|candidate| {
            candidate.extension().is_some_and(|extension| {
                extension.eq_ignore_ascii_case("json") || extension.eq_ignore_ascii_case("pec")
            })
        })
        .collect::<Vec<PathBuf>>();
    candidates.sort();

    let mut last_error = None;
    for candidate in candidates {
        match Chart::from_bytes(&fs::read(candidate)?) {
            Ok(chart) => return Ok(chart),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        ChartError::InvalidChart("no chart JSON was found in the directory".into())
    }))
}

fn load_archive(bytes: &[u8]) -> Result<Chart> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut info = None;
    let mut chart_names = Vec::new();

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name().replace('\\', "/");
        let lower = name.to_ascii_lowercase();
        if lower.ends_with("info.txt")
            || lower.ends_with("info.yml")
            || lower.ends_with("info.yaml")
        {
            let mut text = String::new();
            if entry.read_to_string(&mut text).is_ok() {
                info = Some(text);
            }
        } else if lower.ends_with(".json") || lower.ends_with(".pec") {
            chart_names.push(name);
        }
    }

    if let Some(preferred) = info.as_deref().and_then(chart_name_from_info)
        && let Some(name) = chart_names
            .iter()
            .find(|name| name.as_str() == preferred || name.ends_with(&format!("/{preferred}")))
            .cloned()
    {
        let mut source = String::new();
        archive.by_name(&name)?.read_to_string(&mut source)?;
        return Chart::from_bytes(source.as_bytes());
    }

    chart_names.sort();
    let mut last_error = None;
    for name in chart_names {
        let mut source = String::new();
        archive.by_name(&name)?.read_to_string(&mut source)?;
        match Chart::from_bytes(source.as_bytes()) {
            Ok(chart) => return Ok(chart),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        ChartError::InvalidChart("PEZ archive does not contain a supported chart file".into())
    }))
}

fn chart_name_from_info(info: &str) -> Option<String> {
    info.lines().find_map(|line| {
        let line = line.trim();
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case("chart")
            .then(|| value.trim().trim_matches(['\'', '"']).replace('\\', "/"))
    })
}

#[derive(Clone, Copy, Debug, Default)]
struct RawBeat(f64);

impl<'de> Deserialize<'de> for RawBeat {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::de::Error as _;

        let value = Value::deserialize(deserializer)?;
        let beat = match value {
            Value::Array(parts) if parts.len() >= 3 => {
                let whole = value_f64(&parts[0]).unwrap_or(0.0);
                let numerator = value_f64(&parts[1]).unwrap_or(0.0);
                let denominator = value_f64(&parts[2]).unwrap_or(1.0);
                if denominator.abs() <= f64::EPSILON {
                    return Err(D::Error::custom("beat denominator must not be zero"));
                }
                whole + numerator / denominator
            }
            other => value_f64(&other)
                .ok_or_else(|| D::Error::custom("expected a beat triple or number"))?,
        };
        if !beat.is_finite() {
            return Err(D::Error::custom("beat coordinate must be finite"));
        }
        Ok(Self(beat))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRpeBpm {
    #[serde(default = "default_bpm")]
    bpm: f64,
    #[serde(default)]
    start_time: RawBeat,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawRpeMeta {
    #[serde(rename = "RPEVersion", default)]
    rpe_version: Value,
    #[serde(default)]
    id: Value,
    #[serde(default)]
    name: Value,
    #[serde(default)]
    song: Value,
    #[serde(default)]
    background: Value,
    #[serde(default)]
    illustration: Value,
    #[serde(default)]
    composer: Value,
    #[serde(default)]
    charter: Value,
    #[serde(default)]
    level: Value,
    #[serde(default)]
    duration: Value,
    #[serde(default)]
    offset: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRpeChart {
    #[serde(rename = "META", default)]
    meta: RawRpeMeta,
    #[serde(rename = "BPMList", default)]
    bpm_list: Vec<RawRpeBpm>,
    #[serde(default)]
    judge_line_list: Vec<RawRpeLine>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEvent {
    #[serde(default)]
    start: f64,
    #[serde(default)]
    end: f64,
    #[serde(default)]
    start_time: RawBeat,
    #[serde(default)]
    end_time: RawBeat,
    #[serde(default = "default_easing")]
    easing_type: i32,
    #[serde(default)]
    easing_left: f64,
    #[serde(default = "one")]
    easing_right: f64,
    #[serde(default)]
    bezier: u8,
    #[serde(default)]
    bezier_points: [f64; 4],
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawEventLayer {
    #[serde(default)]
    alpha_events: Option<Vec<RawEvent>>,
    #[serde(default)]
    move_x_events: Option<Vec<RawEvent>>,
    #[serde(default)]
    move_y_events: Option<Vec<RawEvent>>,
    #[serde(default)]
    rotate_events: Option<Vec<RawEvent>>,
    #[serde(default)]
    speed_events: Option<Vec<RawEvent>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawExtended {
    #[serde(default)]
    scale_x_events: Option<Vec<RawEvent>>,
    #[serde(default)]
    scale_y_events: Option<Vec<RawEvent>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRpeLine {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Texture", default)]
    texture: String,
    #[serde(default)]
    father: Option<isize>,
    #[serde(default)]
    rotate_with_father: bool,
    #[serde(default)]
    is_cover: Value,
    #[serde(default)]
    z_order: i32,
    #[serde(default)]
    anchor: Option<[f64; 2]>,
    #[serde(default)]
    event_layers: Option<Vec<Option<RawEventLayer>>>,
    #[serde(default)]
    extended: Option<RawExtended>,
    #[serde(default)]
    notes: Option<Vec<RawRpeNote>>,
    #[serde(default)]
    notes_above: Option<Vec<RawRpeNote>>,
    #[serde(default)]
    notes_below: Option<Vec<RawRpeNote>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRpeNote {
    #[serde(rename = "type")]
    kind: u8,
    #[serde(default)]
    above: Value,
    #[serde(default)]
    start_time: RawBeat,
    #[serde(default)]
    end_time: Option<RawBeat>,
    #[serde(default)]
    position_x: f64,
    #[serde(default)]
    y_offset: f64,
    #[serde(default = "default_alpha_value")]
    alpha: Value,
    #[serde(default = "one")]
    size: f64,
    #[serde(default = "one")]
    speed: f64,
    #[serde(default)]
    is_fake: Value,
    #[serde(default)]
    visible_time: f64,
    #[serde(default)]
    tint: Option<[u8; 3]>,
}

fn parse_rpe(value: Value) -> Result<Chart> {
    let raw: RawRpeChart = serde_json::from_value(value)?;
    let mut bpm = raw
        .bpm_list
        .into_iter()
        .map(|point| BpmPoint::new(point.start_time.0, point.bpm))
        .collect::<Vec<_>>();
    if bpm.is_empty() {
        bpm.push(BpmPoint::new(0.0, 120.0));
    }
    let tempo = TempoMap::new(bpm.clone());
    let line_count = raw.judge_line_list.len();
    let mut lines = Vec::with_capacity(line_count);

    for (line_id, raw_line) in raw.judge_line_list.into_iter().enumerate() {
        let mut events = JudgeLineEvents::default();
        for layer in raw_line.event_layers.into_iter().flatten().flatten() {
            let mut parsed_layer = JudgeLineEventLayer::default();
            append_rpe_events(&mut parsed_layer.alpha, layer.alpha_events, &tempo);
            append_rpe_events(&mut parsed_layer.move_x, layer.move_x_events, &tempo);
            append_rpe_events(&mut parsed_layer.move_y, layer.move_y_events, &tempo);
            append_rpe_events(&mut parsed_layer.rotate, layer.rotate_events, &tempo);
            append_rpe_events(&mut parsed_layer.speed, layer.speed_events, &tempo);
            sort_event_layer(&mut parsed_layer);

            events.alpha.extend(parsed_layer.alpha.iter().cloned());
            events.move_x.extend(parsed_layer.move_x.iter().cloned());
            events.move_y.extend(parsed_layer.move_y.iter().cloned());
            events.rotate.extend(parsed_layer.rotate.iter().cloned());
            events.speed.extend(parsed_layer.speed.iter().cloned());
            events.layers.push(parsed_layer);
        }
        if let Some(extended) = raw_line.extended {
            append_rpe_events(&mut events.scale_x, extended.scale_x_events, &tempo);
            append_rpe_events(&mut events.scale_y, extended.scale_y_events, &tempo);
        }
        sort_line_events(&mut events);

        let mut notes = Vec::new();
        for raw_note in raw_line.notes.into_iter().flatten() {
            notes.push(parse_rpe_note(
                raw_note,
                line_id,
                notes.len(),
                None,
                &tempo,
            )?);
        }
        for raw_note in raw_line.notes_above.into_iter().flatten() {
            notes.push(parse_rpe_note(
                raw_note,
                line_id,
                notes.len(),
                Some(true),
                &tempo,
            )?);
        }
        for raw_note in raw_line.notes_below.into_iter().flatten() {
            notes.push(parse_rpe_note(
                raw_note,
                line_id,
                notes.len(),
                Some(false),
                &tempo,
            )?);
        }

        let default_speed = if events.layers.is_empty() {
            events
                .speed
                .first()
                .filter(|event| event.start_time <= 0.0)
                .map_or_else(
                    || if events.speed.is_empty() { 10.0 } else { 0.0 },
                    |event| event.start,
                )
        } else {
            0.0
        };
        for note in &mut notes {
            note.start_height =
                speed_height_at_layers(&events, note.start_time, RPE_SPEED_FACTOR, default_speed);
            note.end_height =
                speed_height_at_layers(&events, note.end_time, RPE_SPEED_FACTOR, default_speed);
        }

        let parent = raw_line
            .father
            .filter(|parent| *parent >= 0)
            .map(|parent| parent as usize);
        if parent.is_some_and(|parent| parent >= line_count) {
            return Err(ChartError::InvalidChart(format!(
                "judge line {line_id} references missing parent {parent:?}"
            )));
        }
        lines.push(JudgeLine {
            id: line_id,
            name: raw_line.name,
            texture: (!raw_line.texture.is_empty()).then_some(raw_line.texture),
            parent,
            rotate_with_parent: raw_line.rotate_with_father,
            is_cover: value_bool(&raw_line.is_cover).unwrap_or(false),
            z_order: raw_line.z_order,
            anchor: raw_line.anchor.unwrap_or([0.5, 0.5]),
            notes,
            events,
            speed_factor: RPE_SPEED_FACTOR,
            default_speed,
            bpm: None,
        });
    }
    validate_parent_graph(&lines)?;

    let metadata = ChartMetadata {
        id: value_string(&raw.meta.id),
        name: value_string(&raw.meta.name),
        song: value_string(&raw.meta.song),
        background: value_string(&raw.meta.background),
        illustration: value_string(&raw.meta.illustration),
        composer: value_string(&raw.meta.composer),
        charter: value_string(&raw.meta.charter),
        level: value_string(&raw.meta.level),
        duration: value_f64(&raw.meta.duration).filter(|duration| *duration >= 0.0),
        offset: value_f64(&raw.meta.offset).unwrap_or(0.0) / 1000.0,
        rpe_version: value_u32(&raw.meta.rpe_version),
    };
    Ok(finalize_chart(
        metadata,
        ChartFormat::Rpe,
        bpm,
        tempo,
        lines,
    ))
}

fn append_rpe_events(
    destination: &mut Vec<ScalarEvent>,
    source: Option<Vec<RawEvent>>,
    tempo: &TempoMap,
) {
    destination.extend(source.into_iter().flatten().map(|event| ScalarEvent {
        start_beat: Some(event.start_time.0),
        end_beat: Some(event.end_time.0),
        start_time: tempo.beat_to_seconds(event.start_time.0),
        end_time: tempo.beat_to_seconds(event.end_time.0),
        start: event.start,
        end: event.end,
        easing_type: event.easing_type,
        easing_left: event.easing_left,
        easing_right: event.easing_right,
        bezier: event.bezier,
        bezier_points: event.bezier_points,
    }));
}

fn sort_event_layer(layer: &mut JudgeLineEventLayer) {
    for events in [
        &mut layer.alpha,
        &mut layer.move_x,
        &mut layer.move_y,
        &mut layer.rotate,
        &mut layer.speed,
    ] {
        events.sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
    }
}

fn parse_rpe_note(
    raw: RawRpeNote,
    line_id: usize,
    id: usize,
    above_override: Option<bool>,
    tempo: &TempoMap,
) -> Result<Note> {
    let kind = match raw.kind {
        1 => NoteType::Tap,
        2 => NoteType::Hold,
        3 => NoteType::Flick,
        4 => NoteType::Drag,
        other => {
            return Err(ChartError::InvalidChart(format!(
                "unknown RPE note type {other} on judge line {line_id}"
            )));
        }
    };
    let start_beat = raw.start_time.0;
    let mut end_beat = raw.end_time.unwrap_or(raw.start_time).0;
    if kind != NoteType::Hold {
        end_beat = start_beat;
    }
    end_beat = end_beat.max(start_beat);
    let start_time = tempo.beat_to_seconds(start_beat);
    let end_time = tempo.beat_to_seconds(end_beat).max(start_time);

    Ok(Note {
        id,
        line_id,
        kind,
        start_beat: Some(start_beat),
        end_beat: Some(end_beat),
        start_time,
        end_time,
        position_x: raw.position_x,
        y_offset: raw.y_offset,
        alpha: value_f64(&raw.alpha).unwrap_or(255.0),
        size: raw.size.max(0.0),
        speed: raw.speed,
        visible_time: raw.visible_time.max(0.0),
        above: above_override.unwrap_or_else(|| value_bool(&raw.above).unwrap_or(true)),
        fake: value_bool(&raw.is_fake).unwrap_or(false),
        tint: raw.tint,
        start_height: 0.0,
        end_height: 0.0,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPgrChart {
    format_version: u32,
    #[serde(default)]
    offset: f64,
    #[serde(default)]
    judge_line_list: Vec<RawPgrLine>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPgrLine {
    #[serde(default = "default_bpm")]
    bpm: f64,
    #[serde(rename = "judgeLineDisappearEvents", default)]
    alpha_events: Vec<RawPgrEvent>,
    #[serde(rename = "judgeLineRotateEvents", default)]
    rotate_events: Vec<RawPgrEvent>,
    #[serde(rename = "judgeLineMoveEvents", default)]
    move_events: Vec<RawPgrEvent>,
    #[serde(default)]
    speed_events: Vec<RawPgrSpeedEvent>,
    #[serde(default)]
    notes_above: Vec<RawPgrNote>,
    #[serde(default)]
    notes_below: Vec<RawPgrNote>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPgrEvent {
    #[serde(default)]
    start_time: f64,
    #[serde(default)]
    end_time: f64,
    #[serde(default)]
    start: f64,
    #[serde(default)]
    end: f64,
    #[serde(default)]
    start2: f64,
    #[serde(default)]
    end2: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPgrSpeedEvent {
    #[serde(default)]
    start_time: f64,
    #[serde(default)]
    end_time: f64,
    #[serde(default)]
    value: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPgrNote {
    #[serde(rename = "type")]
    kind: u8,
    #[serde(default)]
    time: f64,
    #[serde(default)]
    position_x: f64,
    #[serde(default)]
    hold_time: f64,
    #[serde(default = "one")]
    speed: f64,
}

fn parse_pgr(value: Value) -> Result<Chart> {
    let raw: RawPgrChart = serde_json::from_value(value)?;
    if !matches!(raw.format_version, 1 | 3) {
        return Err(ChartError::UnsupportedFormat(format!(
            "PGR formatVersion {} (supported: 1 and 3)",
            raw.format_version
        )));
    }

    let first_bpm = raw
        .judge_line_list
        .first()
        .map_or(120.0, |line| valid_bpm(line.bpm));
    let bpm = vec![BpmPoint::new(0.0, first_bpm)];
    let tempo = TempoMap::new(bpm.clone());
    let mut lines = Vec::with_capacity(raw.judge_line_list.len());

    for (line_id, raw_line) in raw.judge_line_list.into_iter().enumerate() {
        let line_bpm = valid_bpm(raw_line.bpm);
        let time_scale = 60.0 / 32.0 / line_bpm;
        let mut events = JudgeLineEvents {
            alpha: raw_line
                .alpha_events
                .iter()
                .map(|event| pgr_event(event, time_scale, |value| value))
                .collect(),
            rotate: raw_line
                .rotate_events
                .iter()
                .map(|event| pgr_event(event, time_scale, |value| value))
                .collect(),
            move_x: raw_line
                .move_events
                .iter()
                .map(|event| {
                    pgr_event(event, time_scale, |value| {
                        pgr_move_x(value, raw.format_version)
                    })
                })
                .collect(),
            move_y: raw_line
                .move_events
                .iter()
                .map(|event| {
                    let mut converted = pgr_event(event, time_scale, |value| {
                        pgr_move_y(value, raw.format_version)
                    });
                    if raw.format_version == 3 {
                        converted.start = pgr_move_y(event.start2, raw.format_version);
                        converted.end = pgr_move_y(event.end2, raw.format_version);
                    }
                    converted
                })
                .collect(),
            speed: raw_line
                .speed_events
                .into_iter()
                .map(|event| {
                    ScalarEvent::seconds(
                        event.start_time * time_scale,
                        event.end_time * time_scale,
                        event.value,
                        event.value,
                    )
                })
                .collect(),
            ..JudgeLineEvents::default()
        };
        sort_line_events(&mut events);

        let default_speed = events
            .speed
            .first()
            .filter(|event| event.start_time <= 0.0)
            .map_or(0.0, |event| event.start);
        let mut notes = Vec::new();
        for raw_note in raw_line.notes_above {
            notes.push(parse_pgr_note(
                raw_note,
                line_id,
                notes.len(),
                true,
                time_scale,
            )?);
        }
        for raw_note in raw_line.notes_below {
            notes.push(parse_pgr_note(
                raw_note,
                line_id,
                notes.len(),
                false,
                time_scale,
            )?);
        }
        for note in &mut notes {
            note.start_height = speed_height_at(
                &events.speed,
                note.start_time,
                1.0 / RPE_HEIGHT_RATIO,
                default_speed,
            );
            note.end_height = speed_height_at(
                &events.speed,
                note.end_time,
                1.0 / RPE_HEIGHT_RATIO,
                default_speed,
            );
        }

        lines.push(JudgeLine {
            id: line_id,
            name: format!("Judge line {line_id}"),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            is_cover: false,
            z_order: 0,
            anchor: [0.5, 0.5],
            notes,
            events,
            speed_factor: 1.0 / RPE_HEIGHT_RATIO,
            default_speed,
            bpm: Some(line_bpm),
        });
    }

    let metadata = ChartMetadata {
        offset: raw.offset,
        ..ChartMetadata::default()
    };
    Ok(finalize_chart(
        metadata,
        ChartFormat::Pgr,
        bpm,
        tempo,
        lines,
    ))
}

fn pgr_event(event: &RawPgrEvent, time_scale: f64, convert: impl Fn(f64) -> f64) -> ScalarEvent {
    ScalarEvent::seconds(
        event.start_time * time_scale,
        event.end_time * time_scale,
        convert(event.start),
        convert(event.end),
    )
}

fn pgr_move_x(value: f64, format_version: u32) -> f64 {
    let normalized = if format_version == 1 {
        let x = (value - value.rem_euclid(1000.0)) / 1000.0;
        (-880.0 + x * 2.0) / 880.0
    } else {
        -1.0 + value * 2.0
    };
    normalized * RPE_WIDTH * 0.5
}

fn pgr_move_y(value: f64, format_version: u32) -> f64 {
    let normalized = if format_version == 1 {
        let y = value.rem_euclid(1000.0);
        (-520.0 + y * 2.0) / 520.0
    } else {
        -1.0 + value * 2.0
    };
    normalized * RPE_HEIGHT * 0.5
}

fn parse_pgr_note(
    raw: RawPgrNote,
    line_id: usize,
    id: usize,
    above: bool,
    time_scale: f64,
) -> Result<Note> {
    let kind = match raw.kind {
        1 => NoteType::Tap,
        2 => NoteType::Drag,
        3 => NoteType::Hold,
        4 => NoteType::Flick,
        other => {
            return Err(ChartError::InvalidChart(format!(
                "unknown PGR note type {other} on judge line {line_id}"
            )));
        }
    };
    let start_time = raw.time * time_scale;
    let end_time = if kind == NoteType::Hold {
        (raw.time + raw.hold_time.max(0.0)) * time_scale
    } else {
        start_time
    };
    Ok(Note {
        id,
        line_id,
        kind,
        start_beat: None,
        end_beat: None,
        start_time,
        end_time,
        position_x: raw.position_x * (2.0 * 9.0 / 160.0) * (RPE_WIDTH * 0.5),
        y_offset: 0.0,
        alpha: 1.0,
        size: 1.0,
        speed: if kind == NoteType::Hold {
            1.0
        } else {
            raw.speed
        },
        visible_time: 999_999.0,
        above,
        fake: false,
        tint: None,
        start_height: 0.0,
        end_height: 0.0,
    })
}

#[derive(Default)]
struct RawPecLine {
    speed: Vec<(f64, f64)>,
    alpha: Vec<RawPecEvent>,
    move_x: Vec<RawPecEvent>,
    move_y: Vec<RawPecEvent>,
    rotate: Vec<RawPecEvent>,
    notes: Vec<RawPecNote>,
}

#[derive(Clone)]
struct RawPecEvent {
    start_beat: f64,
    end_beat: f64,
    end: f64,
    easing_type: i32,
}

impl RawPecEvent {
    fn fixed(beat: f64, value: f64) -> Self {
        Self {
            start_beat: beat,
            end_beat: beat,
            end: value,
            easing_type: 1,
        }
    }

    fn animated(start_beat: f64, end_beat: f64, end: f64, easing_type: i32) -> Self {
        Self {
            start_beat,
            end_beat,
            end,
            easing_type,
        }
    }
}

struct RawPecNote {
    kind: NoteType,
    start_beat: f64,
    end_beat: f64,
    position_x: f64,
    above: bool,
    fake: bool,
    speed: f64,
    size: f64,
}

fn parse_pec(source: &str) -> Result<Chart> {
    let mut lines = source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty());
    let (offset_line, offset_source) = lines
        .next()
        .ok_or_else(|| ChartError::InvalidChart("PEC chart is empty".into()))?;
    let mut offset_tokens = offset_source.split_whitespace();
    let offset_ms = pec_token::<f64>(&mut offset_tokens, offset_line + 1, "offset")?;
    let mut raw_lines = Vec::<RawPecLine>::new();
    let mut bpm = Vec::<BpmPoint>::new();
    let mut last_note = None::<(usize, usize)>;

    for (source_line, source) in lines {
        let line_number = source_line + 1;
        let mut tokens = source.split_whitespace();
        let Some(command) = tokens.next() else {
            continue;
        };
        match command {
            "bp" => {
                let beat = pec_token(&mut tokens, line_number, "BPM time")?;
                let value = pec_token(&mut tokens, line_number, "BPM")?;
                bpm.push(BpmPoint::new(beat, valid_bpm(value)));
            }
            "n1" | "n2" | "n3" | "n4" => {
                let line_id = pec_token::<usize>(&mut tokens, line_number, "judge-line id")?;
                let start_beat = pec_token(&mut tokens, line_number, "note time")?;
                let kind = match command {
                    "n1" => NoteType::Tap,
                    "n2" => NoteType::Hold,
                    "n3" => NoteType::Flick,
                    "n4" => NoteType::Drag,
                    _ => unreachable!(),
                };
                let end_beat = if kind == NoteType::Hold {
                    pec_token(&mut tokens, line_number, "Hold end time")?
                } else {
                    start_beat
                };
                let position_x = pec_token::<f64>(&mut tokens, line_number, "note X")? / 1024.0
                    * (RPE_WIDTH * 0.5);
                let above = pec_binary(&mut tokens, line_number, "note side")?;
                let fake = pec_binary(&mut tokens, line_number, "fake flag")?;
                let note = RawPecNote {
                    kind,
                    start_beat,
                    end_beat: end_beat.max(start_beat),
                    position_x,
                    above,
                    fake,
                    speed: 1.0,
                    size: 1.0,
                };
                let line = pec_line(&mut raw_lines, line_id);
                line.notes.push(note);
                last_note = Some((line_id, line.notes.len() - 1));
                while let Some(modifier) = tokens.next() {
                    let value = pec_token::<f64>(&mut tokens, line_number, "note modifier")?;
                    let note = raw_lines[line_id]
                        .notes
                        .last_mut()
                        .expect("the note was just inserted");
                    match modifier {
                        "#" => note.speed = value,
                        "&" => note.size = value.max(0.0),
                        _ => {
                            return Err(pec_error(
                                line_number,
                                format!("unknown note modifier `{modifier}`"),
                            ));
                        }
                    }
                }
            }
            "#" | "&" => {
                let (line_id, note_id) = last_note.ok_or_else(|| {
                    pec_error(line_number, "note modifier appears before any note")
                })?;
                let value = pec_token::<f64>(&mut tokens, line_number, "note modifier")?;
                let note = &mut raw_lines[line_id].notes[note_id];
                if command == "#" {
                    note.speed = value;
                } else {
                    note.size = value.max(0.0);
                }
            }
            "cv" | "cp" | "cd" | "ca" | "cm" | "cr" | "cf" => {
                let line_id = pec_token::<usize>(&mut tokens, line_number, "judge-line id")?;
                let start = pec_token::<f64>(&mut tokens, line_number, "event start time")?;
                let line = pec_line(&mut raw_lines, line_id);
                match command {
                    "cv" => {
                        let speed = pec_token::<f64>(&mut tokens, line_number, "speed")?;
                        line.speed.push((start, speed / 5.85));
                    }
                    "cp" => {
                        let x = pec_token(&mut tokens, line_number, "line X")?;
                        let y = pec_token(&mut tokens, line_number, "line Y")?;
                        line.move_x.push(RawPecEvent::fixed(start, x));
                        line.move_y.push(RawPecEvent::fixed(start, y));
                    }
                    "cd" => {
                        let rotation = pec_token::<f64>(&mut tokens, line_number, "rotation")?;
                        line.rotate.push(RawPecEvent::fixed(start, -rotation));
                    }
                    "ca" => {
                        let alpha = pec_token(&mut tokens, line_number, "alpha")?;
                        line.alpha.push(RawPecEvent::fixed(start, alpha));
                    }
                    "cm" => {
                        let end = pec_token(&mut tokens, line_number, "event end time")?;
                        let x = pec_token(&mut tokens, line_number, "line X")?;
                        let y = pec_token(&mut tokens, line_number, "line Y")?;
                        let easing = pec_token(&mut tokens, line_number, "easing")?;
                        line.move_x
                            .push(RawPecEvent::animated(start, end, x, easing));
                        line.move_y
                            .push(RawPecEvent::animated(start, end, y, easing));
                    }
                    "cr" => {
                        let end = pec_token(&mut tokens, line_number, "event end time")?;
                        let rotation = pec_token::<f64>(&mut tokens, line_number, "rotation")?;
                        let easing = pec_token(&mut tokens, line_number, "easing")?;
                        line.rotate
                            .push(RawPecEvent::animated(start, end, -rotation, easing));
                    }
                    "cf" => {
                        let end = pec_token(&mut tokens, line_number, "event end time")?;
                        let alpha = pec_token(&mut tokens, line_number, "alpha")?;
                        line.alpha.push(RawPecEvent::animated(start, end, alpha, 2));
                    }
                    _ => unreachable!(),
                }
            }
            _ => {
                return Err(pec_error(
                    line_number,
                    format!("unknown command `{command}`"),
                ));
            }
        }
        if let Some(extra) = tokens.next() {
            return Err(pec_error(
                line_number,
                format!("unexpected extra value `{extra}`"),
            ));
        }
    }

    if bpm.is_empty() {
        bpm.push(BpmPoint::new(0.0, 120.0));
    }
    let tempo = TempoMap::new(bpm.clone());
    let mut chart_lines = Vec::with_capacity(raw_lines.len());
    for (line_id, mut raw_line) in raw_lines.into_iter().enumerate() {
        raw_line.speed.sort_by(|a, b| a.0.total_cmp(&b.0));
        let speed = raw_line
            .speed
            .into_iter()
            .map(|(beat, value)| {
                let time = tempo.beat_to_seconds(beat);
                let mut event = ScalarEvent::seconds(time, time, value, value);
                event.start_beat = Some(beat);
                event.end_beat = Some(beat);
                event
            })
            .collect::<Vec<_>>();
        let default_speed = speed
            .first()
            .filter(|event| event.start_time <= 0.0)
            .map_or(0.0, |event| event.start);
        let events = JudgeLineEvents {
            alpha: pec_events(raw_line.alpha, &tempo, |value| value)?,
            move_x: pec_events(raw_line.move_x, &tempo, |value| {
                (value / 2048.0 * 2.0 - 1.0) * (RPE_WIDTH * 0.5)
            })?,
            move_y: pec_events(raw_line.move_y, &tempo, |value| {
                (value / 1400.0 * 2.0 - 1.0) * (RPE_HEIGHT * 0.5)
            })?,
            rotate: pec_events(raw_line.rotate, &tempo, |value| value)?,
            speed,
            scale_x: vec![ScalarEvent::seconds(0.0, 0.0, 3.91 / 6.0, 3.91 / 6.0)],
            scale_y: Vec::new(),
            layers: Vec::new(),
        };
        let mut notes = raw_line
            .notes
            .into_iter()
            .enumerate()
            .map(|(id, note)| {
                let start_time = tempo.beat_to_seconds(note.start_beat);
                let end_time = tempo.beat_to_seconds(note.end_beat).max(start_time);
                Note {
                    id,
                    line_id,
                    kind: note.kind,
                    start_beat: Some(note.start_beat),
                    end_beat: Some(note.end_beat),
                    start_time,
                    end_time,
                    position_x: note.position_x,
                    y_offset: 0.0,
                    alpha: 1.0,
                    size: note.size,
                    speed: note.speed,
                    visible_time: 999_999.0,
                    above: note.above,
                    fake: note.fake,
                    tint: None,
                    start_height: 0.0,
                    end_height: 0.0,
                }
            })
            .collect::<Vec<_>>();
        for note in &mut notes {
            note.start_height = speed_height_at(&events.speed, note.start_time, 1.0, default_speed);
            note.end_height = speed_height_at(&events.speed, note.end_time, 1.0, default_speed);
        }
        chart_lines.push(JudgeLine {
            id: line_id,
            name: format!("Judge line {line_id}"),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            is_cover: false,
            z_order: 0,
            anchor: [0.5, 0.5],
            notes,
            events,
            speed_factor: 1.0,
            default_speed,
            bpm: None,
        });
    }

    let metadata = ChartMetadata {
        offset: offset_ms / 1000.0 - 0.15,
        ..ChartMetadata::default()
    };
    Ok(finalize_chart(
        metadata,
        ChartFormat::Pec,
        bpm,
        tempo,
        chart_lines,
    ))
}

fn pec_events(
    mut events: Vec<RawPecEvent>,
    tempo: &TempoMap,
    convert: impl Fn(f64) -> f64,
) -> Result<Vec<ScalarEvent>> {
    events.sort_by(|a, b| {
        a.end_beat
            .total_cmp(&b.end_beat)
            .then(a.start_beat.total_cmp(&b.start_beat))
    });
    let mut output = Vec::with_capacity(events.len());
    let mut current = None;
    let mut last_end = f64::NEG_INFINITY;
    for mut event in events {
        if event.start_beat < last_end {
            event.start_beat = last_end;
        }
        last_end = event.end_beat;
        let end_value = convert(event.end);
        let start_value = if (event.end_beat - event.start_beat).abs() <= f64::EPSILON {
            end_value
        } else {
            current.ok_or_else(|| {
                ChartError::InvalidChart(
                    "PEC interpolating event appears before a concrete value".into(),
                )
            })?
        };
        output.push(ScalarEvent {
            start_beat: Some(event.start_beat),
            end_beat: Some(event.end_beat),
            start_time: tempo.beat_to_seconds(event.start_beat),
            end_time: tempo.beat_to_seconds(event.end_beat),
            start: start_value,
            end: end_value,
            easing_type: event.easing_type,
            easing_left: 0.0,
            easing_right: 1.0,
            bezier: 0,
            bezier_points: [0.0; 4],
        });
        current = Some(end_value);
    }
    Ok(output)
}

fn pec_line(lines: &mut Vec<RawPecLine>, id: usize) -> &mut RawPecLine {
    if lines.len() <= id {
        lines.resize_with(id + 1, RawPecLine::default);
    }
    &mut lines[id]
}

fn pec_token<T>(
    tokens: &mut std::str::SplitWhitespace<'_>,
    line: usize,
    description: &str,
) -> Result<T>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    let source = tokens
        .next()
        .ok_or_else(|| pec_error(line, format!("missing {description}")))?;
    source
        .parse()
        .map_err(|error| pec_error(line, format!("invalid {description} `{source}`: {error}")))
}

fn pec_binary(
    tokens: &mut std::str::SplitWhitespace<'_>,
    line: usize,
    description: &str,
) -> Result<bool> {
    match pec_token::<u8>(tokens, line, description)? {
        0 => Ok(false),
        1 => Ok(true),
        value => Err(pec_error(
            line,
            format!("{description} must be 0 or 1, got {value}"),
        )),
    }
}

fn pec_error(line: usize, message: impl Into<String>) -> ChartError {
    ChartError::InvalidChart(format!("PEC line {line}: {}", message.into()))
}

fn sort_line_events(events: &mut JudgeLineEvents) {
    for list in [
        &mut events.alpha,
        &mut events.move_x,
        &mut events.move_y,
        &mut events.rotate,
        &mut events.speed,
        &mut events.scale_x,
        &mut events.scale_y,
    ] {
        list.retain(|event| {
            event.start_time.is_finite()
                && event.end_time.is_finite()
                && event.start.is_finite()
                && event.end.is_finite()
        });
        list.sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
        for event in list.iter_mut() {
            if event.end_time < event.start_time {
                std::mem::swap(&mut event.start_time, &mut event.end_time);
                std::mem::swap(&mut event.start, &mut event.end);
            }
        }
    }
}

fn validate_parent_graph(lines: &[JudgeLine]) -> Result<()> {
    for start in 0..lines.len() {
        let mut visited = vec![false; lines.len()];
        let mut current = Some(start);
        while let Some(index) = current {
            if visited[index] {
                return Err(ChartError::InvalidChart(format!(
                    "judge-line parent cycle includes line {index}"
                )));
            }
            visited[index] = true;
            current = lines[index].parent;
        }
    }
    Ok(())
}

fn finalize_chart(
    metadata: ChartMetadata,
    format: ChartFormat,
    bpm: Vec<BpmPoint>,
    tempo: TempoMap,
    lines: Vec<JudgeLine>,
) -> Chart {
    let object_duration = lines
        .iter()
        .flat_map(|line| {
            line.notes.iter().map(|note| note.end_time).chain(
                [
                    &line.events.alpha,
                    &line.events.move_x,
                    &line.events.move_y,
                    &line.events.rotate,
                    &line.events.speed,
                    &line.events.scale_x,
                    &line.events.scale_y,
                ]
                .into_iter()
                .flat_map(|events| events.iter().map(|event| event.end_time)),
            )
        })
        .filter(|time| time.is_finite())
        .fold(0.0, f64::max);
    let duration = metadata.duration.unwrap_or(0.0).max(object_duration);
    Chart {
        metadata,
        format,
        bpm,
        lines,
        duration,
        tempo,
    }
}

fn value_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(string) => string.parse().ok(),
        _ => None,
    }
}

fn value_u32(value: &Value) -> Option<u32> {
    value_f64(value).and_then(|number| {
        (number.is_finite() && number >= 0.0 && number <= u32::MAX as f64).then_some(number as u32)
    })
}

fn value_string(value: &Value) -> Option<String> {
    match value {
        Value::String(string) if !string.is_empty() => Some(string.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn value_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(value) => Some(*value),
        Value::Number(number) => number.as_f64().map(|number| number != 0.0),
        Value::String(string) => match string.to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn valid_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() && bpm > 0.0 {
        bpm
    } else {
        120.0
    }
}

const fn default_bpm() -> f64 {
    120.0
}

const fn default_easing() -> i32 {
    1
}

const fn one() -> f64 {
    1.0
}

fn default_alpha_value() -> Value {
    Value::from(255)
}
