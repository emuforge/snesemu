//! What a piece of a line is drawn from, and how the pixels of layers are kept.

use crate::beam::WIDTH;
use crate::memory::VramWords;
use crate::objects::ObjectLine;
use crate::priority::{BACKDROP, OBJECTS, order_of};
use crate::registers::Registers;
use crate::tiles;

/// All that the pixels of a line depend on.
pub struct Scene<'a> {
    /// The registers.
    pub regs: &'a Registers,
    /// VRAM.
    pub vram: &'a VramWords,
    /// The 256 colours of CGRAM.
    pub colours: &'a [u16; 256],
    /// The objects of this line.
    pub objects: &'a ObjectLine,
    /// The line, from 1.
    pub line: u16,
    /// 0 or 1: which field of an interlaced picture this is.
    pub field: u16,
    /// How many lines down in its mosaic block this line is.
    pub mosaic_row: u16,
}

/// Room on both sides of a line, for tiles that are only partly in it.
pub const MARGIN: usize = 8;

/// The pixels of one layer or one screen. In a layer, 0 is transparent. Otherwise, from
/// the top:
/// - 4 bits: the depth. Larger is nearer. It is the highest part, so the nearest of
///   several pixels is the largest number. Only the backdrop of a screen has 0.
/// - 1 bit ([`MATH`]): whether the main screen's math is done with this layer
/// - 3 bits: with direct colour, the tile's palette bits, and otherwise 0
/// - 8 bits: the palette entry, or the direct colour
pub type Pixels = [u16; MARGIN + WIDTH + MARGIN];

/// The lowest bit of the depth. Anything from here on is not the backdrop.
pub const DEPTH: u16 = 1 << 12;

/// Set where a layer has colour math.
pub const MATH: u16 = 1 << 11;

/// A line with no pixels.
pub const EMPTY: Pixels = [0; MARGIN + WIDTH + MARGIN];

/// The bits that all pixels of something share: its depth, and whether it has math.
pub struct Shared {
    /// Each layer's tiles with priority 0 and with priority 1.
    pub backgrounds: [[u16; 2]; 4],
    /// Objects of each priority, without [`MATH`].
    pub objects: [u16; 4],
    /// [`MATH`] if objects with palettes 4 to 7 have it, and otherwise 0. The others never
    /// do.
    pub object_math: u16,
    /// The backdrop of the main screen.
    pub backdrop: u16,
}

impl Shared {
    /// Finds them. `math` is whether there is any colour math.
    pub fn new(regs: &Registers, math: bool) -> Self {
        let order = order_of(regs.bgmode);
        let math_of = |layer: usize| {
            if math && regs.cgadsub & (1 << layer) != 0 { MATH } else { 0 }
        };
        let depth = |depth: u8| u16::from(depth) * DEPTH;
        Shared {
            backgrounds: [0, 1, 2, 3]
                .map(|layer| order.backgrounds[layer].map(|at| depth(at) | math_of(layer))),
            objects: order.objects.map(depth),
            object_math: math_of(OBJECTS),
            backdrop: math_of(BACKDROP),
        }
    }
}

/// Draws eight pixels of a tile.
#[inline(always)]
pub fn put_eight(pixels: &mut Pixels, at: usize, row: u64, shared: u16) {
    let places = (&mut pixels[at..at + 8]).try_into().expect("8 pixels");
    tiles::put::<false>(places, row, shared);
}

/// Gives each pixel of a block the one at the block's left. Blocks are counted from the
/// left of the picture. When registers change within a block, the pixels after that are
/// those that the block's left would have had with the new registers (a guess. SnesLab,
/// "Mosaic" says that the hardware keeps the colour of the block's left).
pub fn mosaic_across(pixels: &mut Pixels, size: usize, from: usize, to: usize) {
    if size > 1 {
        for x in from..to {
            pixels[MARGIN + x] = pixels[MARGIN + x - x % size];
        }
    }
}
