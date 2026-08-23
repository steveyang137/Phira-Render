//! A monochrome frame produced by the renderer.

/// A row-major, monochrome frame.
///
/// `pixels` deliberately contains one byte per logical pixel.  A value of
/// `0` means off and any non-zero value is normalized to `1` by the drawing
/// helpers.  Keeping the logical representation unpacked makes the library
/// useful to previewers and tests; callers that need a packed transport form
/// can use [`Frame::packed_msb_first`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Frame {
    /// Creates an all-black frame.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        let len = width
            .checked_mul(height)
            .expect("frame dimensions overflow the pixel buffer");
        Self {
            width,
            height,
            pixels: vec![0; len],
        }
    }

    /// Returns the pixel at `(x, y)`, or `None` when it is outside the frame.
    #[must_use]
    pub fn get(&self, x: usize, y: usize) -> Option<u8> {
        (x < self.width && y < self.height).then(|| self.pixels[y * self.width + x])
    }

    /// Sets a pixel.  Out-of-bounds coordinates are ignored.
    pub fn set(&mut self, x: isize, y: isize, value: bool) {
        if x >= 0 && y >= 0 {
            let (x, y) = (x as usize, y as usize);
            if x < self.width && y < self.height {
                self.pixels[y * self.width + x] = u8::from(value);
            }
        }
    }

    /// Clears every pixel.
    pub fn clear(&mut self) {
        self.pixels.fill(0);
    }

    /// Number of lit pixels in the logical frame.
    #[must_use]
    pub fn lit_pixels(&self) -> usize {
        self.pixels.iter().filter(|pixel| **pixel != 0).count()
    }

    /// Packs pixels into bytes, most-significant bit first within each byte.
    ///
    /// The final byte is zero-padded when the pixel count is not a multiple
    /// of eight.  This method is intentionally transport-neutral: no USB,
    /// SPI, PIO, DMA, or device-specific framing is performed here.
    #[must_use]
    pub fn packed_msb_first(&self) -> Vec<u8> {
        let mut packed = vec![0; self.pixels.len().div_ceil(8)];
        for (index, pixel) in self.pixels.iter().enumerate() {
            if *pixel != 0 {
                packed[index / 8] |= 1 << (7 - (index % 8));
            }
        }
        packed
    }
}
