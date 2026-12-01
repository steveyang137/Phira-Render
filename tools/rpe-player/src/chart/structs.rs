use std::fmt;

/// Time in the standalone renderer is represented as milliseconds.
///
/// We retain fractional milliseconds internally so BPM fractions do not
/// accumulate rounding error. Frame timestamps are rounded to `u64` only at
/// the output boundary.
pub type TimeMs = f64;

pub const RPE_WIDTH: f64 = 1350.0;
pub const RPE_HEIGHT: f64 = 900.0;

/// The native RPE time tuple `(bar, numerator, denominator)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BeatTime {
    pub bar: i32,
    pub numerator: i32,
    pub denominator: i32,
}

impl BeatTime {
    pub const fn new(bar: i32, numerator: i32, denominator: i32) -> Self {
        Self {
            bar,
            numerator,
            denominator,
        }
    }

    pub fn beats(self) -> f64 {
        if self.denominator == 0 {
            return self.bar as f64;
        }
        self.bar as f64 + self.numerator as f64 / self.denominator as f64
    }
}

/// One BPM change in beat coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BpmChange {
    pub beat: f64,
    pub bpm: f64,
}

/// A scalar RPE animation event after its time tuple has been converted to
/// milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScalarEvent {
    pub start_ms: TimeMs,
    pub end_ms: TimeMs,
    pub start: f64,
    pub end: f64,
    pub easing_type: i32,
}

/// The subset of judge-line events needed by the first renderer.
#[derive(Clone, Debug, Default)]
pub struct LineEvents {
    pub alpha: Vec<ScalarEvent>,
    pub move_x: Vec<ScalarEvent>,
    pub move_y: Vec<ScalarEvent>,
    pub rotate: Vec<ScalarEvent>,
    pub speed: Vec<ScalarEvent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteType {
    Tap,
    Hold,
    Flick,
    Drag,
}

impl fmt::Display for NoteType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tap => "tap",
            Self::Hold => "hold",
            Self::Flick => "flick",
            Self::Drag => "drag",
        })
    }
}

/// A normalized note. `position_x` is in the same normalized horizontal
/// coordinate used by prpr (`positionX / (RPE_WIDTH / 2)`).
#[derive(Clone, Debug)]
pub struct Note {
    pub line_id: usize,
    pub time_ms: TimeMs,
    pub end_time_ms: TimeMs,
    pub duration_ms: TimeMs,
    pub position_x: f32,
    pub y_offset: f32,
    pub note_type: NoteType,
    pub speed: f32,
    pub size: f32,
    pub alpha: f32,
    pub visible_time_ms: TimeMs,
    pub above: bool,
    pub fake: bool,
}

impl Note {
    pub fn is_hold(&self) -> bool {
        self.note_type == NoteType::Hold
    }
}

/// A judge line and the indices of notes attached to it.
#[derive(Clone, Debug)]
pub struct JudgeLine {
    pub id: usize,
    pub name: String,
    pub texture: String,
    pub parent: Option<usize>,
    pub rotate_with_parent: bool,
    pub is_cover: bool,
    pub z_order: i32,
    pub events: LineEvents,
    pub additional_layers: Vec<LineEvents>,
    pub note_indices: Vec<usize>,
}

impl JudgeLine {
    pub fn layers(&self) -> impl Iterator<Item = &LineEvents> + Clone {
        std::iter::once(&self.events).chain(&self.additional_layers)
    }
}

/// The parsed chart used by the renderer.
#[derive(Clone, Debug)]
pub struct Chart {
    pub rpe_version: i32,
    /// `META.offset`, in milliseconds. This is a playback-clock offset, not
    /// a beat offset.
    pub offset_ms: i64,
    pub bpm: Vec<BpmChange>,
    pub judge_lines: Vec<JudgeLine>,
    /// Flattened notes make inspection and future batching straightforward.
    pub notes: Vec<Note>,
    pub duration_ms: TimeMs,
    pub warnings: Vec<String>,
}

impl Chart {
    pub fn note_count(&self) -> usize {
        self.notes.len()
    }
}
