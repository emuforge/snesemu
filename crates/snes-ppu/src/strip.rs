//! Strips of tiles: what a layer's map has in one of its rows, which the 8 lines of the row
//! share.
//!
//! A line only looks at the map where no line of the same strip did. It only draws the tiles
//! that have pixels, so a layer that is mostly empty costs little.

use std::ops::Range;

use crate::background::{is_large, map_address, shared_by_tile, tile_address};
use crate::beam::WIDTH;
use crate::memory::VRAM_WORDS;
use crate::priority::MODES;
use crate::scene::{MARGIN, Pixels, Scene, Shared};
use crate::tiles;
use crate::unchanged::{Pages, page_of};

/// What the tiles of a strip depend on. VRAM is the rest, see [`Strips::vram_changed`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Source {
    /// The row, which counts 8 pixels, also if the map's tiles have 16.
    row: u16,
    bgmode: u8,
    map: u8,
    first_tiles: u8,
    direct: bool,
    shared: [u16; 2],
}

/// 8 pixels of a strip. Tiles with 16 are two of these.
#[derive(Clone, Copy, Debug, Default)]
struct Tile {
    /// Where the rows of the tile start in VRAM, which is a multiple of 8. In the lowest
    /// three bits is what the number of the row is changed by: 7 for a tile that is flipped,
    /// and otherwise 0. [`FLIP_X`] is in the highest bit.
    rows: u16,
    /// The bits that its pixels share.
    shared: u16,
}

/// 8 pixels that are put into a screen.
#[derive(Clone, Copy, Default)]
struct Row {
    pixels: [u8; 8],
    /// The bits that they share.
    shared: u16,
    /// Where the first one is.
    at: u16,
}

/// How many tiles can be seen in a line at most.
const MOST_TILES: usize = WIDTH / 8 + 1;

/// The tile's left and right are flipped.
const FLIP_X: u16 = 0x8000;

/// How many times 8 pixels a layer is wide at most: 64 tiles with 16 pixels. Narrower ones
/// repeat in it.
const COLUMNS: usize = 128;

/// One layer's strip.
#[derive(Clone, Debug)]
struct Strip {
    source: Source,
    /// A bit for each tile that is in `tiles`.
    found: u128,
    /// A bit for each of these that has any pixels, in any of its rows.
    solid: u128,
    /// What these use of VRAM, with the map. This is at least what is needed for them.
    pages: Pages,
    tiles: [Tile; COLUMNS],
}

/// The last strip of each layer. They remember what they were made from, but for VRAM.
#[derive(Clone, Debug)]
pub struct Strips {
    layers: [Strip; 4],
    /// They are from before the last change of VRAM.
    old: bool,
}

impl Strips {
    /// With nothing found.
    pub fn new() -> Self {
        let strip = Strip {
            source: Source::default(),
            found: 0,
            solid: 0,
            pages: 0,
            tiles: [Tile::default(); COLUMNS],
        };
        Strips { layers: [0; 4].map(|_| strip.clone()), old: false }
    }

    /// Forgets all that was found, which has to be after any change of VRAM. Only drawing
    /// does that, as VRAM mostly changes many times before it.
    pub fn vram_changed(&mut self) {
        self.old = true;
    }

    /// What the last line of a layer used of VRAM. It can be more than that.
    pub fn pages(&self, layer: usize) -> Pages {
        self.layers[layer].pages
    }

    /// Puts a layer into `screen`, where the pixel that is nearer is kept. All pixels of the
    /// tiles in `range` are put there, so some can be outside.
    ///
    /// This is for modes without high resolution, and for layers without offset-per-tile.
    /// `line` is the layer's, without its scroll.
    pub fn add(
        &mut self,
        scene: &Scene<'_>,
        shared: &Shared,
        layer: usize,
        line: u16,
        range: Range<usize>,
        screen: &mut Pixels,
    ) {
        if std::mem::take(&mut self.old) {
            for strip in &mut self.layers {
                strip.forget();
            }
        }
        let strip = &mut self.layers[layer];
        match MODES[scene.regs.mode()].words[layer] {
            1 => strip.add::<1>(scene, shared, layer, line, range, screen),
            2 => strip.add::<2>(scene, shared, layer, line, range, screen),
            _ => strip.add::<4>(scene, shared, layer, line, range, screen),
        }
    }
}

impl Strip {
    fn forget(&mut self) {
        self.found = 0;
        self.solid = 0;
        self.pages = 0;
    }

    fn add<const WORDS: usize>(
        &mut self,
        scene: &Scene<'_>,
        shared: &Shared,
        layer: usize,
        line: u16,
        range: Range<usize>,
        screen: &mut Pixels,
    ) {
        let regs = scene.regs;
        let y = line + regs.vofs[layer];
        let source = Source {
            row: y >> 3,
            bgmode: regs.bgmode,
            map: regs.bgsc[layer],
            first_tiles: regs.tiles[layer],
            direct: regs.direct_colour(),
            shared: shared.backgrounds[layer],
        };
        if self.source != source {
            self.source = source;
            self.forget();
        }

        let hofs = usize::from(regs.hofs[layer]);
        let fine = hofs % 8;
        let first = (range.start + fine) / 8;
        let count = (range.end - 1 + fine) / 8 + 1 - first;
        // Bit 0 is for the first tile. There are never more than 33.
        let left = hofs / 8 + first;
        let seen = (1 << count) - 1;
        let turn = (left % COLUMNS) as u32;
        let mut missing = seen & !(self.found.rotate_right(turn) as u64);
        while missing != 0 {
            let column = (left + missing.trailing_zeros() as usize) % COLUMNS;
            missing &= missing - 1;
            self.find::<WORDS>(scene, shared, layer, column, y);
        }

        // All rows are read before any is put into the screen. That way, the compiler
        // works on 8 pixels at once in the second loop, and not one by one.
        let row = y & 7;
        let mut solid = seen & (self.solid.rotate_right(turn) as u64);
        let mut rows = [Row::default(); MOST_TILES];
        let mut used = 0;
        while solid != 0 {
            let place = solid.trailing_zeros() as usize;
            solid &= solid - 1;
            let tile = self.tiles[(left + place) % COLUMNS];
            let address = usize::from(tile.rows & !FLIP_X ^ row);
            let pixels = tiles::row_aligned::<WORDS>(scene.vram, address, tile.rows & FLIP_X != 0);
            if pixels == 0 {
                continue;
            }
            let at = MARGIN + (first + place) * 8 - fine;
            rows[used] = Row { pixels: pixels.to_le_bytes(), shared: tile.shared, at: at as u16 };
            used += 1;
        }
        for row in &rows[..used] {
            let at = usize::from(row.at);
            let places = (&mut screen[at..at + 8]).try_into().expect("8 pixels");
            tiles::put_nearer(places, &row.pixels, row.shared);
        }
    }

    /// Finds the tile of a column. `y` is any line of the strip.
    fn find<const WORDS: usize>(
        &mut self,
        scene: &Scene<'_>,
        shared: &Shared,
        layer: usize,
        column: usize,
        y: u16,
    ) {
        let map = map_address(scene, layer, (column * 8) as u16, y);
        let entry = scene.vram[map];
        let (flip_x, flip_y) = (entry & 0x4000 != 0, entry & 0x8000 != 0);
        let mut tile = entry & 0x3FF;
        if is_large(scene.regs, layer) {
            tile += 16 * u16::from((y & 8 != 0) != flip_y);
            tile += u16::from((column & 1 != 0) != flip_x);
        }
        let address = tile_address::<WORDS>(scene.regs, layer, tile);
        let is_solid = scene.vram[address..][..WORDS * 8].iter().fold(0, |all, word| all | word);

        // A tile starts at a multiple of its size, so it is all in one page.
        self.pages |= page_of(map) | page_of(address);
        let bit = 1 << column;
        self.found |= bit;
        if is_solid != 0 {
            self.solid |= bit;
        }
        self.tiles[column] = Tile {
            rows: address as u16 | (u16::from(flip_y) * 7) | (u16::from(flip_x) * FLIP_X),
            shared: shared_by_tile::<WORDS>(scene.regs, shared, layer, entry),
        };
    }
}

const _: () = assert!(VRAM_WORDS <= FLIP_X as usize);
