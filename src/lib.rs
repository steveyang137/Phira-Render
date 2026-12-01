//! Parse Phira/Phigros charts and render an arbitrary time point as a fixed
//! resolution black-and-white frame.
//!
//! This crate intentionally stops at `Frame`: audio playback, PNG encoding,
//! compression, USB/serial protocols, Pico firmware, PIO, and DMA belong to
//! the caller.

#![forbid(unsafe_code)]

pub mod chart;
pub mod frame;
pub mod renderer;
pub mod timeline;

pub use chart::{
    BeatTime, Chart, ChartError, ChartFormat, ChartMetadata, JudgeLine, JudgeLineEventLayer,
    JudgeLineEvents, Note, NoteKind, NoteType, ScalarEvent,
};
pub use frame::Frame;
pub use renderer::{Frames, RenderOptions, Renderer, RendererError};
pub use timeline::{BpmPoint, TempoMap};
