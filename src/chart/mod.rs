//! Chart loading and the format-independent chart model.

mod model;
pub mod parser;

pub use model::{
    BeatTime, Chart, ChartFormat, ChartMetadata, JudgeLine, JudgeLineEventLayer, JudgeLineEvents,
    Note, NoteKind, NoteType, RPE_HEIGHT, RPE_HEIGHT_RATIO, RPE_WIDTH, ScalarEvent,
};
pub use parser::{ChartError, Result};
