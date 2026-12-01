//! Character conversion: bitmaps become tiles, in a buffer of two tiles in I-RAM. From fullsnes,
//! "SA-1 DMA Transfers" and "SA-1 Character Conversion". The tiles' format is in the SNESdev
//! Wiki's "Tiles".
//!
//! **Type 1** reads a bitmap in BW-RAM. While it is on, the main processor's reads of BW-RAM in
//! banks $40-4F get tiles, as the bitmap would be as tiles in the same order as in VRAM. The
//! documents do not say how an address becomes a tile. This is how it is done here, and **it is our
//! guess** of what they describe:
//!
//! - The lower 18 bits of the address, divided by a tile's bytes, are the tile's number. The rest
//!   is the byte in it. A row of tiles is as long as the 8 lines of the bitmap that it comes from,
//!   so each row starts at the same address in both. This is why SDA has to be a multiple of a row.
//!   SDA does not matter for anything else, but for which tile is the first.
//! - The first dot is in the lowest bits of the first byte, as in the bitmap's addresses.
//! - A tile is converted when the main processor first reads it. Its bytes then come from the
//!   buffer, so writing there changes them. The first tile goes to the first half of the buffer,
//!   the next one to the second half, and so on in turns. They can be read in any order.
//! - The first tile is ready, with SFR's flag, as soon as a DMA at BW-RAM's speed could have
//!   read it. No other tile takes time: that speed is twice as fast as the main processor's DMA.
//! - It starts with the write of $2236, with or without DCNT's bit for DMA. fullsnes asks if that
//!   bit is off.
//! - It ends with bit 7 of CDMA, or when DCNT has something else. SFR's flag stays.
//! - Only banks $40-4F change. The main processor can still use and write BW-RAM elsewhere.
//!
//! **Type 2** takes dots, one in each of $2240 to $224F. The first 8 are one row of a
//! tile and the next 8 another. Also guesses:
//!
//! - **A write to $2247 or $224F converts its 8 dots,** as the next of the buffer's 16 rows. After
//!   the last one comes the first. It takes no time, and sets no flag.
//! - A write to $2236 or DCNT starts with the first row again.
//!
//! For both, the lower bits of the buffer's address, which have to be 0, are ignored. The reserved
//! number of colours is as 2 bits, and reserved widths are as 32 tiles.

use forge_state::state_struct;

use crate::NEVER;
use crate::chip::Chip;
use crate::dma::Dma;
use crate::map;
use crate::signals::main;
use crate::timing::DMA_SLOW;

/// The fewest clocks that the first tile takes: the one with 2 bits for each dot.
pub(crate) const FIRST_TILE: u64 = 16 * DMA_SLOW;
/// The most, with 8 bits.
const LONGEST: u64 = 64 * DMA_SLOW;
/// There are as many tiles with 2 bits.
const MOST_TILES: u32 = 0x4_0000 / 16;

/// How tiles are made: CDMA and DDA.
#[derive(Clone, Copy, Debug)]
struct Format {
    /// The bits of a dot: 2, 4 or 8.
    depth: u32,
    /// How many tiles are in a row.
    width: u32,
    /// Where the buffer is in I-RAM.
    buffer: u32,
}

impl Format {
    fn new(dma: &Dma) -> Self {
        let depth = match dma.parameters & 3 {
            0 => 8,
            1 => 4,
            _ => 2,
        };
        let width = 1 << (dma.parameters >> 2 & 7).min(5);
        Self { depth, width, buffer: dma.destination() & !(depth * 16 - 1) }
    }

    /// The bytes of a tile.
    fn size(&self) -> u32 {
        self.depth * 8
    }
}

/// A conversion of type 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Conversion {
    /// The number of the first tile.
    first: u32,
    /// The one that was converted last.
    last: Option<u32>,
    /// When the first one is ready, until it is.
    pub ready: u64,
}
state_struct!(Conversion { first, last, ready });

impl Conversion {
    /// Whether it can be like this at a time: it was loaded.
    pub(crate) fn is_sane(&self, now: u64) -> bool {
        self.first < MOST_TILES
            && self.last.is_none_or(|last| last < MOST_TILES)
            && (self.ready == NEVER || (now + 1..=now + LONGEST).contains(&self.ready))
    }

    pub(crate) fn new(dma: &Dma, clock: u64) -> Self {
        let size = Format::new(dma).size();
        let first = (dma.source() & 0x3_FFFF) / size;
        Self { first, last: None, ready: clock + u64::from(size) * DMA_SLOW }
    }
}

/// What type 2 keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rows {
    /// BRF.
    dots: [u8; 16],
    /// The next of the buffer's 16 rows.
    next: u32,
}
state_struct!(Rows { dots, next });

impl Rows {
    /// Whether they can be like this: they were loaded.
    pub(crate) fn is_sane(&self) -> bool {
        self.next < 16
    }

    pub(crate) const POWER_ON: Self = Self { dots: [0; 16], next: 0 };

    /// Goes back to the first row.
    pub(crate) fn start(&mut self) {
        self.next = 0;
    }
}

impl Chip {
    /// Makes the first tile if its time has come.
    pub(crate) fn make_first_tile(&mut self, clock: u64, ram: &[u8]) {
        let Some(conversion) = &mut self.dma.conversion else { return };
        if conversion.ready <= clock {
            conversion.ready = NEVER;
            let first = conversion.first;
            self.signals.main_flags |= main::CONVERSION;
            if self.dma.conversion.as_ref().is_some_and(|it| it.last.is_none()) {
                self.make_tile(first, Format::new(&self.dma), ram);
            }
        }
    }

    /// What the main processor reads in banks $40-4F, if type 1 is on.
    pub(crate) fn read_tiles(&mut self, address: u32, ram: &[u8]) -> Option<u8> {
        let conversion = self.dma.conversion.as_ref()?;
        let format = Format::new(&self.dma);
        let at = address & 0x3_FFFF;
        let tile = at / format.size();
        let half = (tile ^ conversion.first) & 1;
        if conversion.last != Some(tile) {
            self.make_tile(tile, format, ram);
        }
        let byte = format.buffer + half * format.size() + at % format.size();
        Some(self.i_ram[byte as usize % self.i_ram.len()])
    }

    /// Converts a tile of type 1.
    fn make_tile(&mut self, tile: u32, format: Format, ram: &[u8]) {
        let Some(conversion) = &mut self.dma.conversion else { return };
        conversion.last = Some(tile);
        let half = (tile ^ conversion.first) & 1;
        let Format { depth, width, .. } = format;
        let column = tile % width;
        let corner = (tile - column) * format.size() + column * depth;
        for line in 0..8 {
            let start = corner + line * width * depth;
            let mut packed = [0; 8];
            for (at, byte) in (start..start + depth).zip(&mut packed) {
                *byte = map::in_ram(at, ram.len()).map_or(0, |at| ram[at]);
            }
            let packed = u64::from_le_bytes(packed);
            let dots = std::array::from_fn(|dot| (packed >> (dot as u32 * depth)) as u8);
            self.put_row(dots, half * 8 + line, format);
        }
    }

    /// Writes a dot of type 2, $2240 to $224F.
    pub(crate) fn write_dot(&mut self, register: u16, value: u8) {
        let at = usize::from(register & 0xF);
        self.dma.rows.dots[at] = value;
        if at % 8 == 7 && self.dma.takes_dots() {
            let row = self.dma.rows.next;
            self.dma.rows.next = (row + 1) % 16;
            let dots = std::array::from_fn(|dot| self.dma.rows.dots[at - 7 + dot]);
            self.put_row(dots, row, Format::new(&self.dma));
        }
    }

    /// Writes 8 dots as one of the buffer's 16 rows, and uses only as many bits as a dot has. Each
    /// 16 bytes of a tile have two planes, with one byte of each for a row.
    fn put_row(&mut self, dots: [u8; 8], row: u32, format: Format) {
        let dots = u64::from_le_bytes(dots);
        let start = format.buffer + row / 8 * format.size() + row % 8 * 2;
        for plane in 0..format.depth {
            // The lowest bits of the 8 bytes become one byte, with the first in bit 7. No two of
            // the products' bits are at the same place, so none carries.
            let bits = dots >> plane & 0x0101_0101_0101_0101;
            let byte = bits.wrapping_mul(0x8040_2010_0804_0201) >> 56;
            let at = start + plane / 2 * 16 + plane % 2;
            self.i_ram[at as usize % self.i_ram.len()] = byte as u8;
        }
    }
}
