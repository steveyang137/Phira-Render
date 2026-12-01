use crate::{chart::NoteType, frame::Frame};

use super::judge_line::Point;

const BASE_TEXTURE_WIDTH: f64 = 989.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct BinaryTexture {
    width: usize,
    height: usize,
    stride: usize,
    pixels: &'static [u8],
    fill_hollow_hold: bool,
}

impl BinaryTexture {
    fn from_pbm(bytes: &'static [u8]) -> Self {
        assert!(
            bytes.starts_with(b"P4"),
            "built-in texture is not a binary PBM"
        );
        let mut cursor = 2;
        let width = parse_number(bytes, &mut cursor);
        let height = parse_number(bytes, &mut cursor);
        assert!(width != 0 && height != 0, "built-in texture is empty");

        assert!(
            bytes.get(cursor).is_some_and(u8::is_ascii_whitespace),
            "built-in PBM has no raster separator"
        );
        if bytes[cursor] == b'\r' && bytes.get(cursor + 1) == Some(&b'\n') {
            cursor += 2;
        } else {
            cursor += 1;
        }

        let stride = width.div_ceil(8);
        let raster_len = stride
            .checked_mul(height)
            .expect("built-in texture dimensions overflow");
        let pixels = bytes
            .get(cursor..cursor + raster_len)
            .expect("built-in PBM raster is truncated");
        Self {
            width,
            height,
            stride,
            pixels,
            fill_hollow_hold: false,
        }
    }

    fn is_lit(self, x: usize, y: usize) -> bool {
        let byte = self.pixels[y * self.stride + x / 8];
        byte & (1 << (7 - x % 8)) != 0
    }

    fn sample(self, x: usize, y: usize) -> bool {
        if self.is_lit(x, y) {
            return true;
        }
        // A luminance-thresholded Hold can have a hollow tail and solid head.
        // Use the opposite end's cross-section only where the center is dark.
        let opposite_y = self.height - 1 - y;
        self.fill_hollow_hold
            && !self.is_lit(self.width / 2, y)
            && self.is_lit(self.width / 2, opposite_y)
            && self.is_lit(x, opposite_y)
    }

    pub(super) fn aspect_ratio(self) -> f64 {
        self.height as f64 / self.width as f64
    }

    pub(super) const fn height(self) -> usize {
        self.height
    }

    pub(super) fn display_width(self, base_width: f64) -> f64 {
        base_width * self.width as f64 / BASE_TEXTURE_WIDTH
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HoldAtlas {
    pub tail: usize,
    pub head: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct NoteTexture {
    pub image: BinaryTexture,
    pub hold_atlas: Option<HoldAtlas>,
}

pub(super) fn note_texture(kind: NoteType, multiple_hint: bool) -> NoteTexture {
    let (bytes, hold_atlas): (&'static [u8], Option<HoldAtlas>) = match (kind, multiple_hint) {
        (NoteType::Tap, false) => (include_bytes!("../../assets/phi-origin/click.pbm"), None),
        (NoteType::Tap, true) => (include_bytes!("../../assets/phi-origin/click_mh.pbm"), None),
        (NoteType::Drag, false) => (include_bytes!("../../assets/phi-origin/drag.pbm"), None),
        (NoteType::Drag, true) => (include_bytes!("../../assets/phi-origin/drag_mh.pbm"), None),
        (NoteType::Flick, false) => (include_bytes!("../../assets/phi-origin/flick.pbm"), None),
        (NoteType::Flick, true) => (include_bytes!("../../assets/phi-origin/flick_mh.pbm"), None),
        (NoteType::Hold, false) => (
            include_bytes!("../../assets/phi-origin/hold.pbm"),
            Some(HoldAtlas { tail: 50, head: 50 }),
        ),
        (NoteType::Hold, true) => (
            include_bytes!("../../assets/phi-origin/hold_mh.pbm"),
            Some(HoldAtlas { tail: 99, head: 99 }),
        ),
    };
    let mut image = BinaryTexture::from_pbm(bytes);
    if let Some(atlas) = hold_atlas {
        image.fill_hollow_hold = !image.is_lit(image.width / 2, atlas.tail);
    }
    NoteTexture { image, hold_atlas }
}

pub(super) fn draw_texture(
    frame: &mut Frame,
    texture: BinaryTexture,
    center: Point,
    horizontal: Point,
    vertical: Point,
    width: f64,
    height: f64,
) {
    let start = center.offset(vertical.scaled(-height * 0.5));
    let end = center.offset(vertical.scaled(height * 0.5));
    draw_texture_region(
        frame,
        texture,
        0,
        texture.height,
        start,
        end,
        horizontal,
        width,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_texture_region(
    frame: &mut Frame,
    texture: BinaryTexture,
    source_y_start: usize,
    source_y_end: usize,
    start: Point,
    end: Point,
    horizontal: Point,
    width: f64,
) {
    if source_y_start >= source_y_end || source_y_end > texture.height || width <= 0.0 {
        return;
    }
    let axis = Point {
        x: end.x - start.x,
        y: end.y - start.y,
    };
    let length = axis.x.hypot(axis.y);
    if length <= f64::EPSILON {
        return;
    }
    let vertical = axis.scaled(1.0 / length);
    let half_width = width * 0.5;
    let corners = [
        start.offset(horizontal.scaled(-half_width)),
        start.offset(horizontal.scaled(half_width)),
        end.offset(horizontal.scaled(-half_width)),
        end.offset(horizontal.scaled(half_width)),
    ];
    let min_x = corners
        .iter()
        .map(|point| point.x)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0) as isize;
    let max_x = corners
        .iter()
        .map(|point| point.x)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(frame.width.saturating_sub(1) as f64) as isize;
    let min_y = corners
        .iter()
        .map(|point| point.y)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0) as isize;
    let max_y = corners
        .iter()
        .map(|point| point.y)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(frame.height.saturating_sub(1) as f64) as isize;

    if min_x > max_x || min_y > max_y {
        return;
    }
    let source_height = source_y_end - source_y_start;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let relative = Point {
                x: x as f64 - start.x,
                y: y as f64 - start.y,
            };
            let u = (relative.x * horizontal.x + relative.y * horizontal.y) / width + 0.5;
            let v = (relative.x * vertical.x + relative.y * vertical.y) / length;
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            let source_x = ((u * texture.width as f64) as usize).min(texture.width - 1);
            let source_y =
                source_y_start + ((v * source_height as f64) as usize).min(source_height - 1);
            if texture.sample(source_x, source_y) {
                frame.set(x, y, true);
            }
        }
    }
}

fn parse_number(bytes: &[u8], cursor: &mut usize) -> usize {
    loop {
        while bytes.get(*cursor).is_some_and(u8::is_ascii_whitespace) {
            *cursor += 1;
        }
        if bytes.get(*cursor) != Some(&b'#') {
            break;
        }
        while bytes.get(*cursor).is_some_and(|byte| *byte != b'\n') {
            *cursor += 1;
        }
    }
    let start = *cursor;
    while bytes.get(*cursor).is_some_and(u8::is_ascii_digit) {
        *cursor += 1;
    }
    std::str::from_utf8(&bytes[start..*cursor])
        .expect("built-in PBM dimension is not UTF-8")
        .parse()
        .expect("built-in PBM dimension is invalid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_masks_have_expected_dimensions() {
        let click = note_texture(NoteType::Tap, false).image;
        let flick_mh = note_texture(NoteType::Flick, true).image;
        let hold = note_texture(NoteType::Hold, false);
        assert_eq!((click.width, click.height), (989, 100));
        assert_eq!((flick_mh.width, flick_mh.height), (1089, 300));
        assert_eq!(hold.hold_atlas.unwrap().tail, 50);
        assert!(click.pixels.iter().any(|byte| *byte != 0));
    }
}
