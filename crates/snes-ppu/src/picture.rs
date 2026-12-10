//! The finished picture.

use std::ops::Range;

use forge_state::{StateIo, Stateful, state_enum};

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Row {
    /// 256 pixels.
    #[default]
    Low,
    /// 256 pixels, each twice.
    Doubled,
    /// 512 pixels.
    High,
}
state_enum!(Row { Low, Doubled, High });

impl Row {
    /// How many values `pixels` of the 256 have.
    fn values(self, pixels: usize) -> usize {
        if self == Row::Low { pixels } else { pixels * 2 }
    }
}

/// How far the picture that is being drawn has come.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// The line, which counts from 0. All lines before it are drawn.
    pub line: u16,
    /// How many of its pixels are drawn.
    pub drawn: usize,
    /// The field.
    pub field: u16,
}

/// The parts of a [`Buffer`] that later pictures still need, for a state.
#[derive(Debug, Default)]
struct Needed {
    rows: Vec<Row>,
    /// Their pixels, one after the other, as little-endian words.
    pixels: Vec<u8>,
}

impl Stateful for Needed {
    fn state(&mut self, io: &mut StateIo) {
        let Needed { rows, pixels } = self;
        rows.state(io);
        io.blob(pixels);
    }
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

    /// Saves or loads what later pictures still need. `place` is how far the one that is being
    /// drawn has come, if there is one. That is what is already drawn of it. If the last finished
    /// picture was interlaced, it is also all of that one, as the next picture can keep its
    /// other field. Otherwise it is nothing. After a load, what is not there is black, and the
    /// last picture is also black if it is not there.
    pub fn state(&mut self, place: Option<Place>, io: &mut StateIo) {
        // Whether it was interlaced, had high resolution, and had 239 lines.
        let (width, height, interlaced) = self.shape;
        let mut shape = [interlaced, interlaced && width == STRIDE, interlaced && height == ROWS];
        shape.state(io);
        let mut interlaces = place.is_some() && self.interlaced;
        interlaces.state(io);
        if io.loading() {
            self.pixels.fill(0);
            self.rows.fill(Row::Low);
            self.interlaced = interlaces;
            self.shape = match shape {
                [false, ..] => (WIDTH, 224, false),
                [true, wide, tall] => {
                    (if wide { STRIDE } else { WIDTH }, if tall { ROWS } else { 2 * 224 }, true)
                }
            };
        }
        let mut needed = Needed::default();
        if !io.loading() {
            self.save(place, &mut needed);
        }
        needed.state(io);
        if io.loading() && self.load_needed(place, &needed).is_none() {
            io.fail("the picture has parts that do not fit");
        }
    }

    /// How many pixels of a row are needed, of 256.
    fn needed(&self, row: usize, place: Option<Place>) -> usize {
        if let Some(Place { line, drawn, field }) = place {
            let fields = if self.interlaced { 2 } else { 1 };
            let current = self.row(line, field);
            if row == current && drawn > 0 {
                return drawn;
            }
            if row < current && (current - row).is_multiple_of(fields) {
                return WIDTH;
            }
        }
        let (_, height, interlaced) = self.shape;
        if interlaced && row < height { WIDTH } else { 0 }
    }

    fn save(&self, place: Option<Place>, needed: &mut Needed) {
        for (row, kind) in self.rows.iter().enumerate() {
            let pixels = self.needed(row, place);
            if pixels != 0 {
                needed.rows.push(*kind);
                let pixels = &self.pixels[row * STRIDE..][..kind.values(pixels)];
                needed.pixels.extend(pixels.iter().flat_map(|pixel| pixel.to_le_bytes()));
            }
        }
    }

    /// Returns nothing if it does not fit. Then only a part of it is there.
    fn load_needed(&mut self, place: Option<Place>, needed: &Needed) -> Option<()> {
        let mut rows = needed.rows.iter();
        let mut left = &needed.pixels[..];
        for row in 0..ROWS {
            let pixels = self.needed(row, place);
            if pixels != 0 {
                let kind = *rows.next()?;
                self.rows[row] = kind;
                let values = kind.values(pixels);
                let (bytes, others) = left.split_at_checked(values * 2)?;
                left = others;
                let there = &mut self.pixels[row * STRIDE..][..values];
                for (pixel, &word) in there.iter_mut().zip(bytes.as_chunks().0) {
                    *pixel = u16::from_le_bytes(word);
                }
                if there.iter().any(|&colour| colour >= 0x8000) {
                    return None;
                }
            }
        }
        (rows.next().is_none() && left.is_empty()).then_some(())
    }

    /// The row that a line is drawn into.
    fn row(&self, line: u16, field: u16) -> usize {
        usize::from(if self.interlaced { line * 2 + field } else { line })
    }

    /// Whether the row of `line`, which counts from 0, is as [`put`](Self::put) leaves it
    /// after all of it was drawn. Rows of an interlaced picture never count.
    pub fn is_as_drawn(&self, line: u16, hires: bool) -> bool {
        let kind = if hires { Row::High } else { Row::Low };
        !self.interlaced && self.rows[usize::from(line)] == kind
    }

    /// Whether the picture that is being drawn is interlaced.
    pub fn interlaced(&self) -> bool {
        self.interlaced
    }

    /// Starts a picture. It keeps its rows until they are drawn again, so that an
    /// interlaced one still has the other field's.
    pub fn begin(&mut self, interlaced: bool) {
        self.interlaced = interlaced;
    }

    /// Returns the slice in the buffer to draw into directly when a piece fits as-is, or `None`
    /// when a low-res piece has to be doubled onto an already high-res row.
    pub fn target_mut(
        &mut self,
        line: u16,
        field: u16,
        place: Range<usize>,
        hires: bool,
    ) -> Option<&mut [u16]> {
        let row = self.row(line, field);
        let kind = &mut self.rows[row];
        let pixels = &mut self.pixels[row * STRIDE..][..STRIDE];
        if place.start == 0 {
            *kind = Row::Low;
        }
        if hires {
            if *kind == Row::Low {
                double(pixels, place.start);
                *kind = Row::High;
            }
            Some(&mut pixels[place.start * 2..place.end * 2])
        } else if *kind == Row::Low {
            Some(&mut pixels[place])
        } else {
            None
        }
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
        let row = self.row(line, field);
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
