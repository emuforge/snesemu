//! The finished picture.

use std::ops::Range;

use crate::beam::WIDTH;

/// Pixels in a row of the buffer, which is also the width of a high resolution picture.
const STRIDE: usize = 2 * WIDTH;
/// Lines of a picture with overscan.
pub const MOST_LINES: usize = 239;
const ROWS: usize = 2 * MOST_LINES;

/// A picture to show. See [`Ppu::picture`](crate::Ppu::picture).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture<'a> {
    /// The colours, with red in bits 0 to 4, green in 5 to 9 and blue in 10 to 14. Bit 15
    /// is 0. Brightness is already in them. Row `y` starts at `y * stride`, and what
    /// follows its `width` pixels is not part of the picture.
    pub pixels: &'a [u16],
    /// 256, or 512 if any line has high resolution. Then the pixels of the others are
    /// doubled.
    pub width: usize,
    /// 224 or 239, or twice that with interlace. Then every other row is of the field
    /// before, and the rows of this one start from its number, 0 or 1.
    pub height: usize,
    /// How many pixels the rows are apart: 512.
    pub stride: usize,
    /// Whether the picture has both fields.
    pub interlaced: bool,
}

/// How a row of the buffer is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// 256 pixels.
    Low,
    /// 256 pixels, each twice.
    Doubled,
    /// 512 pixels.
    High,
}

/// The buffer that lines are drawn into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffer {
    pixels: Box<[u16]>,
    rows: [Row; ROWS],
    /// For the picture that is being drawn.
    interlaced: bool,
    /// Width, height and interlace of the last finished picture.
    shape: (usize, usize, bool),
}

impl Buffer {
    /// A black picture.
    pub fn new() -> Self {
        Buffer {
            pixels: vec![0; STRIDE * ROWS].into_boxed_slice(),
            rows: [Row::Low; ROWS],
            interlaced: false,
            shape: (WIDTH, 224, false),
        }
    }

    /// Takes the state of another one, without using new memory.
    pub fn load(&mut self, other: &Buffer) {
        let Buffer { pixels, rows, interlaced, shape } = self;
        pixels.copy_from_slice(&other.pixels);
        *rows = other.rows;
        *interlaced = other.interlaced;
        *shape = other.shape;
    }

    /// Starts a picture. It keeps its rows until they are drawn again, so that an
    /// interlaced one still has the other field's.
    pub fn begin(&mut self, interlaced: bool) {
        self.interlaced = interlaced;
    }

    /// Draws the pixels `place` of `line`, which counts from 0. `colours` starts with two
    /// for each pixel if `hires` is set, and otherwise with one. The pieces of a line come
    /// from left to right.
    pub fn put(
        &mut self,
        line: u16,
        field: u16,
        place: Range<usize>,
        colours: &[u16],
        hires: bool,
    ) {
        let row = usize::from(if self.interlaced { line * 2 + field } else { line });
        let kind = &mut self.rows[row];
        let pixels = &mut self.pixels[row * STRIDE..][..STRIDE];
        if place.start == 0 {
            *kind = Row::Low;
        }
        let pair = place.start * 2..place.end * 2;
        if hires {
            if *kind == Row::Low {
                double(pixels, place.start);
                *kind = Row::High;
            }
            let len = pair.len();
            pixels[pair].copy_from_slice(&colours[..len]);
        } else if *kind == Row::Low {
            let len = place.len();
            pixels[place].copy_from_slice(&colours[..len]);
        } else {
            for (pair, &colour) in pixels[pair].as_chunks_mut().0.iter_mut().zip(colours) {
                *pair = [colour; 2];
            }
        }
    }

    /// Finishes the picture after `drawn` lines, and gives all its rows the same width. It
    /// has 224 lines, or 239 if more were drawn. Lines that are missing are black. If the
    /// picture before it had another shape, there are no rows of the other field, and
    /// those of this `field` are shown twice.
    pub fn finish(&mut self, drawn: u16, field: u16) {
        let lines = if drawn > 224 { MOST_LINES } else { 224 };
        let fields = if self.interlaced { 2 } else { 1 };
        let height = lines * fields;

        let missing = usize::from(drawn) * fields..height;
        self.pixels[missing.start * STRIDE..missing.end * STRIDE].fill(0);
        self.rows[missing].fill(Row::Low);
        if self.interlaced && (self.shape.1, self.shape.2) != (height, true) {
            for row in (usize::from(field)..height).step_by(2) {
                let other = row ^ 1;
                self.pixels.copy_within(row * STRIDE..(row + 1) * STRIDE, other * STRIDE);
                self.rows[other] = self.rows[row];
            }
        }

        let hires = self.rows[..height].contains(&Row::High);
        for (row, kind) in self.rows[..height].iter_mut().enumerate() {
            let pixels = &mut self.pixels[row * STRIDE..][..STRIDE];
            match (hires, *kind) {
                (true, Row::Low) => {
                    double(pixels, WIDTH);
                    *kind = Row::Doubled;
                }
                (false, Row::Doubled) => {
                    for x in 0..WIDTH {
                        pixels[x] = pixels[x * 2];
                    }
                    *kind = Row::Low;
                }
                _ => {}
            }
        }
        self.shape = (if hires { STRIDE } else { WIDTH }, height, self.interlaced);
    }

    /// The last finished picture, as long as the next has not begun.
    pub fn picture(&self) -> Picture<'_> {
        let (width, height, interlaced) = self.shape;
        Picture {
            pixels: &self.pixels[..height * STRIDE],
            width,
            height,
            stride: STRIDE,
            interlaced,
        }
    }
}

/// Doubles the first `count` pixels of a row, from the last to the first so that none is
/// lost.
fn double(pixels: &mut [u16], count: usize) {
    for x in (0..count).rev() {
        pixels[x * 2] = pixels[x];
        pixels[x * 2 + 1] = pixels[x];
    }
}
