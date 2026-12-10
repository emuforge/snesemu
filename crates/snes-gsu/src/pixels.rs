//! PLOT, RPIX and the two pixel caches.
//!
//! (fullsnes, "GSU-n Pixel-Cache" and "GSU-n Bitmap I/O Ports".) The first cache has up to 8
//! pixels that are next to each other. It goes to the second one when all 8 were drawn, before
//! a pixel somewhere else, and for RPIX. If the second one was not written yet, that waits.
//! From there, they go to the RAM. If not all 8 were drawn, they are put together with
//! what is there, which needs a read and a write for each plane
//! ([why that is the time](crate::timing)).
//!
//! **The RAM has the pixels as soon as the second cache has them,** and only its time is kept.
//! The GSU waits for that time before it reads the RAM, and the main processor does not have
//! the RAM then. **Guesses:** the same time passes if it takes the RAM back, or after STOP. The
//! screen's mode counts when the first cache is passed on, and not when a pixel is drawn.

use crate::Gsu;
use crate::memory::{Log, Memory};

/// How many planes the pixels have. **A guess:** the reserved mode, 2, is like 1.
const PLANES: [u8; 4] = [2, 4, 4, 8];

impl Gsu {
    /// COLOR and GETC: POR can take the upper 4 bits for the lower ones, and can keep the
    /// upper 4 bits of COLR.
    #[inline]
    pub(crate) fn set_colour(&mut self, mut value: u8) {
        if self.por & 4 != 0 {
            value = value & 0xf0 | value >> 4;
        }
        if self.por & 8 != 0 {
            value = self.colr & 0xf0 | value & 0x0f;
        }
        self.colr = value;
    }

    #[inline]
    fn planes(&self) -> u8 {
        PLANES[self.scmr as usize & 3]
    }

    /// Where PLOT and RPIX are: only the low bytes of R1 and R2 count.
    #[inline]
    fn x_and_y(&self) -> (u8, u8) {
        (self.r[1] as u8, self.r[2] as u8)
    }

    /// The colour that PLOT would draw. `None` is transparent.
    ///
    /// Dithering takes COLR's upper 4 bits for every other pixel, but not with 256
    /// colours. Then colour 0 is left out, unless POR says otherwise. With 256 colours and COLR's
    /// upper 4 bits kept, only its lower 4 are looked at for that.
    #[inline]
    fn plot_colour(&self) -> Option<u8> {
        let planes = self.planes();
        let mut colour = self.colr;
        if self.por & 2 != 0 && planes != 8 && (self.r[1] ^ self.r[2]) & 1 != 0 {
            colour >>= 4;
        }
        let looked_at = match planes {
            2 => 0x03,
            8 if self.por & 8 == 0 => 0xff,
            _ => 0x0f,
        };
        (self.por & 1 != 0 || colour & looked_at != 0).then_some(colour)
    }

    /// PLOT, which also moves R1 to the next pixel.
    ///
    /// **A guess:** a transparent pixel does nothing to the caches, wherever it is. fullsnes only
    /// says that R1 is counted up.
    #[inline]
    pub(crate) fn plot<L: Log>(&mut self, memory: &mut Memory<'_, L>) {
        if let Some(colour) = self.plot_colour() {
            let (x, y) = self.x_and_y();
            let at = place(x, y);
            if at != self.pixels_at {
                if self.drawn != 0 {
                    self.pass_pixels(memory);
                }
                self.pixels_at = at;
            }
            let shift = u32::from(x & 7) * 8;
            self.pixels = self.pixels & !(0xff << shift) | u64::from(colour) << shift;
            self.drawn |= 0x80 >> (x & 7);
            if self.drawn == 0xff {
                self.pass_pixels(memory);
            }
        }
        self.r[1] = self.r[1].wrapping_add(1);
    }

    /// Whether PLOT would pass the first cache on, and so needs the RAM.
    pub(crate) fn plot_uses_ram(&self) -> bool {
        let (x, y) = self.x_and_y();
        self.plot_colour().is_some()
            && if place(x, y) == self.pixels_at {
                self.drawn | 0x80 >> (x & 7) == 0xff
            } else {
                self.drawn != 0
            }
    }

    /// RPIX: writes both caches to the RAM, waits for that, and then reads a pixel.
    pub(crate) fn read_pixel<L: Log>(&mut self, memory: &mut Memory<'_, L>) -> u8 {
        if self.drawn != 0 {
            self.pass_pixels(memory);
        }
        self.wait_for_ram();
        let (x, y) = self.x_and_y();
        let row = self.row(x, y);
        let planes = self.planes();
        self.clock += memory.pace.access * u64::from(planes);
        (0..planes).fold(0, |colour, plane| {
            let byte = memory.read_ram(row + plane_offset(plane));
            colour | (byte >> (7 - (x & 7)) & 1) << plane
        })
    }

    /// Passes the first cache on to the second one, and that to the RAM.
    fn pass_pixels<L: Log>(&mut self, memory: &mut Memory<'_, L>) {
        let [y, x] = self.pixels_at.to_be_bytes();
        let row = self.row(x, y);
        let planes = self.planes();
        let pixels = self.pixels;
        let all = self.drawn == 0xff;
        if all {
            for plane in 0..planes {
                let offset = row + plane_offset(plane);
                let byte = gather(pixels >> plane);
                memory.write_ram(offset, byte);
            }
        } else {
            let drawn = self.drawn;
            for plane in 0..planes {
                let offset = row + plane_offset(plane);
                let byte = gather(pixels >> plane) & drawn | memory.read_ram(offset) & !drawn;
                memory.write_ram(offset, byte);
            }
        }
        self.drawn = 0;
        self.pixels = 0;

        self.clock = self.clock.max(self.pixels_ready);
        let accesses = u64::from(planes) * if all { 1 } else { 2 };
        self.pixels_ready = self.clock.max(self.store_ready) + memory.pace.access * accesses;
    }

    /// Where the row of 8 pixels with a pixel is in the RAM.
    ///
    /// **A guess:** Y beyond the screen's height goes on into the next columns, as the formulas
    /// give, and RAMBR does not count. fullsnes mentions that RAMBR may, and that it is
    /// unknown.
    fn row(&self, x: u8, y: u8) -> usize {
        let (column, line) = (x as usize / 8, y as usize / 8);
        let height = if self.por & 0x10 != 0 { 3 } else { self.scmr >> 2 & 1 | self.scmr >> 4 & 2 };
        let tile = match height {
            0 => column * 0x10 + line,
            1 => column * 0x14 + line,
            2 => column * 0x18 + line,
            _ => (line >> 4) * 0x200 + (column >> 4) * 0x100 + (line & 0xf) * 0x10 + (column & 0xf),
        };
        let base = self.scbr as usize * 0x400;
        // The GSU-2 has 17 address lines to the RAM. A tile never crosses the end.
        (base + tile * self.planes() as usize * 8 + (y as usize & 7) * 2) & 0x1_ffff
    }
}

/// What is the same for pixels that can be in the cache at the same time: Y, and X without
/// its lowest 3 bits.
#[inline]
fn place(x: u8, y: u8) -> u16 {
    u16::from_be_bytes([y, x & 0xf8])
}

/// Where a plane of a row is. Two planes are next to each other.
#[inline]
fn plane_offset(plane: u8) -> usize {
    plane as usize / 2 * 0x10 + plane as usize % 2
}

/// The lowest bit of each byte. The lowest byte's is bit 7.
///
/// The multiplication moves the bit of byte `n` from `8 * n` to `63 - n`, and all other
/// products end up outside of the top byte, without any two in the same place.
#[inline]
fn gather(bytes: u64) -> u8 {
    ((bytes & 0x0101_0101_0101_0101).wrapping_mul(0x8040_2010_0804_0201) >> 56) as u8
}
