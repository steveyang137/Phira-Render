//! Minimal RPE chart parser and low-resolution renderer.
//!
//! This crate intentionally does not try to reproduce the full Phira/prpr
//! renderer. It keeps the chart's useful semantic data (notes, judge-line
//! events, and BPM changes) and turns it into a 1-bit framebuffer.

pub mod chart;
pub mod parser;
pub mod renderer;
pub mod timeline;

pub use chart::{Chart, JudgeLine, Note, NoteType};
pub use parser::{ParseError, parse_rpe_file, parse_rpe_str};
pub use renderer::{Frame, Framebuffer, RenderConfig, Renderer, render};
