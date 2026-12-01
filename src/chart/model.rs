//! Format-independent chart data.

use crate::timeline::{BpmPoint, TempoMap};

/// RPE's logical chart width.
pub const RPE_WIDTH: f64 = 1350.0;
/// RPE's logical chart height.
pub const RPE_HEIGHT: f64 = 900.0;
/// The same height ratio used by the Phira player for RPE speed values.
pub const RPE_HEIGHT_RATIO: f64 = 0.83175;

/// A fractional beat coordinate from an RPE time triple.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeatTime(pub f64);

impl BeatTime {
    #[must_use]
    pub const fn new(beat: f64) -> Self {
        Self(beat)
    }

    #[must_use]
    pub const fn beats(self) -> f64 {
        self.0
    }
}

/// The source format used to construct a [`Chart`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChartFormat {
    /// Re:PhiEdit/RPE JSON, normally stored inside a `.pez` archive.
    Rpe,
    /// Native Phigros/PGR JSON.
    Pgr,
    /// PhiEdit/PEC text chart.
    Pec,
}

/// Chart metadata that is useful to callers without loading multimedia files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartMetadata {
    pub id: Option<String>,
    pub name: Option<String>,
    pub song: Option<String>,
    pub background: Option<String>,
    pub illustration: Option<String>,
    pub composer: Option<String>,
    pub charter: Option<String>,
    pub level: Option<String>,
    pub duration: Option<f64>,
    /// Offset in seconds.  `Renderer::render` treats its input as audio time
    /// and subtracts this value before evaluating chart objects.
    pub offset: f64,
    pub rpe_version: Option<u32>,
}

/// A scalar animation event after its timestamps have been normalized to
/// seconds.  `start_beat` and `end_beat` are retained when the source format
/// has beat-based timestamps.
#[derive(Clone, Debug, PartialEq)]
pub struct ScalarEvent {
    pub start_beat: Option<f64>,
    pub end_beat: Option<f64>,
    pub start_time: f64,
    pub end_time: f64,
    pub start: f64,
    pub end: f64,
    pub easing_type: i32,
    pub easing_left: f64,
    pub easing_right: f64,
    pub bezier: u8,
    pub bezier_points: [f64; 4],
}

impl ScalarEvent {
    #[must_use]
    pub fn seconds(start_time: f64, end_time: f64, start: f64, end: f64) -> Self {
        Self {
            start_beat: None,
            end_beat: None,
            start_time,
            end_time,
            start,
            end,
            easing_type: 1,
            easing_left: 0.0,
            easing_right: 1.0,
            bezier: 0,
            bezier_points: [0.0; 4],
        }
    }
}

/// All line animations used by the monochrome renderer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JudgeLineEvents {
    pub alpha: Vec<ScalarEvent>,
    pub move_x: Vec<ScalarEvent>,
    pub move_y: Vec<ScalarEvent>,
    pub rotate: Vec<ScalarEvent>,
    pub speed: Vec<ScalarEvent>,
    pub scale_x: Vec<ScalarEvent>,
    pub scale_y: Vec<ScalarEvent>,
    /// Original RPE event layers. Position, rotation, alpha, and speed values
    /// from these layers are added together by the player.
    pub layers: Vec<JudgeLineEventLayer>,
}

/// One independently evaluated RPE judge-line event layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JudgeLineEventLayer {
    pub alpha: Vec<ScalarEvent>,
    pub move_x: Vec<ScalarEvent>,
    pub move_y: Vec<ScalarEvent>,
    pub rotate: Vec<ScalarEvent>,
    pub speed: Vec<ScalarEvent>,
}

/// The four gameplay note types present in RPE and PGR charts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoteType {
    Tap,
    Hold,
    Flick,
    Drag,
}

/// Common spelling used by Phira's own Rust code.
pub type NoteKind = NoteType;

/// One note attached to a judge line.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: usize,
    pub line_id: usize,
    pub kind: NoteType,
    pub start_beat: Option<f64>,
    pub end_beat: Option<f64>,
    pub start_time: f64,
    pub end_time: f64,
    /// Horizontal offset in RPE logical coordinates.  `0` is the line center.
    pub position_x: f64,
    pub y_offset: f64,
    pub alpha: f64,
    pub size: f64,
    pub speed: f64,
    /// How many seconds before `start_time` the note becomes visible.
    pub visible_time: f64,
    pub above: bool,
    pub fake: bool,
    pub tint: Option<[u8; 3]>,
    /// Integrated line-speed positions at the head and tail of the note.
    pub start_height: f64,
    pub end_height: f64,
}

impl Note {
    #[must_use]
    pub fn is_hold(&self) -> bool {
        self.kind == NoteType::Hold
    }
}

/// A judgment line and its notes.
#[derive(Clone, Debug, PartialEq)]
pub struct JudgeLine {
    pub id: usize,
    pub name: String,
    pub texture: Option<String>,
    pub parent: Option<usize>,
    pub rotate_with_parent: bool,
    pub is_cover: bool,
    pub z_order: i32,
    pub anchor: [f64; 2],
    pub notes: Vec<Note>,
    pub events: JudgeLineEvents,
    /// RPE uses raw speed values with this conversion factor.  PGR lines use
    /// a different factor and the parser records it here as well.
    pub speed_factor: f64,
    pub default_speed: f64,
    pub bpm: Option<f64>,
}

impl JudgeLine {
    #[must_use]
    pub fn new(id: usize) -> Self {
        Self {
            id,
            name: String::new(),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            is_cover: false,
            z_order: 0,
            anchor: [0.5, 0.5],
            notes: Vec::new(),
            events: JudgeLineEvents::default(),
            speed_factor: 10.0 / 45.0 / RPE_HEIGHT_RATIO,
            default_speed: 10.0,
            bpm: None,
        }
    }
}

/// A parsed, reusable chart.  It owns only chart data; media assets in a PEZ
/// archive are deliberately not loaded because this crate produces binary
/// geometry frames rather than audio or textured GPU frames.
#[derive(Clone, Debug)]
pub struct Chart {
    pub metadata: ChartMetadata,
    pub format: ChartFormat,
    pub bpm: Vec<BpmPoint>,
    pub lines: Vec<JudgeLine>,
    pub duration: f64,
    pub(crate) tempo: TempoMap,
}

impl Chart {
    /// Constructs a chart from already normalized data.
    #[must_use]
    pub fn new(metadata: ChartMetadata, bpm: Vec<BpmPoint>, lines: Vec<JudgeLine>) -> Self {
        let tempo = TempoMap::new(bpm.clone());
        let duration = metadata
            .duration
            .filter(|duration| duration.is_finite() && *duration >= 0.0)
            .unwrap_or_else(|| {
                lines
                    .iter()
                    .flat_map(|line| {
                        line.notes
                            .iter()
                            .map(|note| note.end_time)
                            .chain(line.events.alpha.iter().map(|event| event.end_time))
                    })
                    .filter(|time| time.is_finite())
                    .fold(0.0, f64::max)
            });
        Self {
            metadata,
            format: ChartFormat::Rpe,
            bpm,
            lines,
            duration,
            tempo,
        }
    }

    /// Returns the normalized tempo map.
    #[must_use]
    pub fn tempo_map(&self) -> &TempoMap {
        &self.tempo
    }

    /// Converts a beat coordinate using this chart's BPM data.
    #[must_use]
    pub fn beat_to_seconds(&self, beat: f64) -> f64 {
        self.tempo.beat_to_seconds(beat)
    }

    /// Converts a chart-relative second coordinate to beats.
    #[must_use]
    pub fn seconds_to_beat(&self, seconds: f64) -> f64 {
        self.tempo.seconds_to_beat(seconds)
    }
}
