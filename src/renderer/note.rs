use super::texture::{draw_texture, draw_texture_region, note_texture};
use super::{RenderOptions, judge_line::*};
use crate::{
    chart::{JudgeLine, Note, NoteType, RPE_HEIGHT, RPE_WIDTH},
    frame::Frame,
};

pub(super) fn draw_notes(
    frame: &mut Frame,
    line: &JudgeLine,
    state: LineState,
    time: f64,
    options: &RenderOptions,
    multiple_hints: &[bool],
) {
    // A judgment line's alpha controls only the line itself. RPE commonly
    // attaches visible Notes (especially fake visual-effect Notes) to fully
    // transparent helper lines.
    for (index, note) in line.notes.iter().enumerate() {
        let visible_from = note.start_time - note.visible_time;
        let visible_until = note.end_time + options.post_hit_visibility;
        if time < visible_from || time > visible_until || note_alpha(note) < options.alpha_threshold
        {
            continue;
        }

        if note.kind == NoteType::Hold {
            draw_hold(
                frame,
                note,
                state,
                time,
                options,
                multiple_hints.get(index).copied().unwrap_or(false),
            );
        } else {
            let point = note_point(frame, note, state, note.start_height);
            if point.x < -32.0
                || point.x > frame.width as f64 + 32.0
                || point.y < -32.0
                || point.y > frame.height as f64 + 32.0
            {
                continue;
            }
            draw_note_head(
                frame,
                note.kind,
                point,
                state,
                note.size,
                options,
                multiple_hints.get(index).copied().unwrap_or(false),
            );
        }
    }
}

fn draw_hold(
    frame: &mut Frame,
    note: &Note,
    state: LineState,
    time: f64,
    options: &RenderOptions,
    multiple_hint: bool,
) {
    let head_height = if time >= note.start_time {
        state.height
    } else {
        note.start_height
    };
    let head = note_point(frame, note, state, head_height);
    let tail = note_point(frame, note, state, note.end_height);
    let note_texture = note_texture(NoteType::Hold, multiple_hint);
    let texture = note_texture.image;
    let atlas = note_texture
        .hold_atlas
        .expect("Hold texture must define an atlas");
    let base_width = (frame.width as f64 * options.note_width_ratio * note.size).max(2.0);
    let width = texture.display_width(base_width);
    let source_scale = base_width / 989.0;
    let mut tail_cap_length = (atlas.tail as f64 * source_scale)
        .max(options.note_thickness * 0.5)
        .max(1.0);
    let mut head_cap_length = (atlas.head as f64 * source_scale)
        .max(options.note_thickness * 0.5)
        .max(1.0);
    let delta = Point {
        x: head.x - tail.x,
        y: head.y - tail.y,
    };
    let length = delta.x.hypot(delta.y);
    let axis = if length < 0.5 {
        state.normal.scaled(if note.above { 1.0 } else { -1.0 })
    } else {
        delta.scaled(1.0 / length)
    };
    if length < 0.5 {
        let source_start = texture.height() - atlas.head;
        draw_texture_region(
            frame,
            texture,
            source_start,
            texture.height(),
            head.offset(axis.scaled(-head_cap_length)),
            head,
            state.tangent,
            width,
        );
        return;
    }

    let cap_length = tail_cap_length + head_cap_length;
    if cap_length > length {
        let scale = length / cap_length;
        tail_cap_length *= scale;
        head_cap_length *= scale;
    }
    let tail_inner = tail.offset(axis.scaled(tail_cap_length));
    let head_inner = head.offset(axis.scaled(-head_cap_length));
    draw_texture_region(
        frame,
        texture,
        0,
        atlas.tail,
        tail,
        tail_inner,
        state.tangent,
        width,
    );
    draw_texture_region(
        frame,
        texture,
        atlas.tail,
        texture.height() - atlas.head,
        tail_inner,
        head_inner,
        state.tangent,
        width,
    );
    draw_texture_region(
        frame,
        texture,
        texture.height() - atlas.head,
        texture.height(),
        head_inner,
        head,
        state.tangent,
        width,
    );
}

fn note_point(frame: &Frame, note: &Note, state: LineState, note_height: f64) -> Point {
    let along = note.position_x * frame.width as f64 / RPE_WIDTH;
    let side = if note.above { -1.0 } else { 1.0 };
    let distance =
        (note_height - state.height) * frame.height as f64 * 0.5 * note.speed.abs().max(0.01);
    let y_offset = note.y_offset * frame.height as f64 / RPE_HEIGHT * note.speed;
    state
        .position
        .offset(state.tangent.scaled(along))
        .offset(state.normal.scaled(side * distance + y_offset))
}

fn draw_note_head(
    frame: &mut Frame,
    kind: NoteType,
    center: Point,
    state: LineState,
    size: f64,
    options: &RenderOptions,
    multiple_hint: bool,
) {
    let texture = note_texture(kind, multiple_hint).image;
    let base_width = (frame.width as f64 * options.note_width_ratio * size).max(2.0);
    let width = texture.display_width(base_width);
    let minimum_height = match kind {
        NoteType::Flick => options.note_thickness * size * 3.0,
        NoteType::Tap | NoteType::Drag | NoteType::Hold => options.note_thickness * size,
    };
    let height = (width * texture.aspect_ratio())
        .max(minimum_height)
        .max(1.0);
    draw_texture(
        frame,
        texture,
        center,
        state.tangent,
        state.normal,
        width,
        height,
    );
}

fn note_alpha(note: &Note) -> f64 {
    if note.alpha > 1.0 {
        note.alpha / 255.0
    } else {
        note.alpha
    }
    .clamp(0.0, 1.0)
}
