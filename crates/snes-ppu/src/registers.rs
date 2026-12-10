//! The registers that the picture is made from, and the latches of those that are
//! written twice.
//!
//! Formats: SNESdev Wiki, "PPU registers", and Super Famicom Development Wiki,
//! "Registers" (anomie's register document).

use forge_state::state_struct;

/// The latches between the two writes of a register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Latches {
    /// The last byte written to any of $210D-$2114.
    scroll: u8,
    /// The last byte written to one of the four horizontal ones.
    scroll_x: u8,
    /// The last byte written to any of $210D, $210E and $211B-$2120.
    mode7: u8,
}
state_struct!(Latches { scroll, scroll_x, mode7 });

/// What was written to the registers that the picture depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registers {
    /// $2100: forced blank (bit 7) and brightness.
    pub inidisp: u8,
    /// $2101: the sizes of objects and where their tiles are.
    pub obsel: u8,
    /// $2105: the mode, BG3's priority in mode 1 and the tile sizes.
    pub bgmode: u8,
    /// $2106: the mosaic's size and layers.
    pub mosaic: u8,
    /// $2107-$210A: each layer's map.
    pub bgsc: [u8; 4],
    /// $210B and $210C: where each layer's tiles are, in steps of 4K words.
    pub tiles: [u8; 4],
    /// The horizontal scroll of each layer, 10 bits.
    pub hofs: [u16; 4],
    /// The vertical scroll of each layer, 10 bits.
    pub vofs: [u16; 4],
    /// $211A: mode 7's flips, and what is outside its map.
    pub m7sel: u8,
    /// $211B-$211E: the matrix A, B, C and D.
    pub matrix: [i16; 4],
    /// Mode 7's scroll (X and Y), 13 bits with a sign.
    pub m7_scroll: [i16; 2],
    /// $211F and $2120: mode 7's centre (X and Y), 13 bits with a sign.
    pub m7_centre: [i16; 2],
    /// $2123-$2125: the windows of BG1 and BG2, BG3 and BG4, and objects and colour.
    pub window_select: [u8; 3],
    /// $2126-$2129: left and right of window 1, and then of window 2.
    pub window_edges: [u8; 4],
    /// $212A and $212B: how the two windows are combined.
    pub window_logic: [u8; 2],
    /// $212C and $212D: the layers of the main screen and the sub screen.
    pub screens: [u8; 2],
    /// $212E and $212F: the layers that windows hide on each.
    pub windowed: [u8; 2],
    /// $2130: where colours are black, where there is no math, and direct colour.
    pub cgwsel: u8,
    /// $2131: which layers have colour math, and which kind.
    pub cgadsub: u8,
    /// $2132: the fixed colour, 15 bits.
    pub fixed_colour: u16,
    /// $2133: interlace, overscan, pseudo-hires and EXTBG.
    pub setini: u8,
}
state_struct!(Registers {
    inidisp,
    obsel,
    bgmode,
    mosaic,
    bgsc,
    tiles,
    hofs,
    vofs,
    m7sel,
    matrix,
    m7_scroll,
    m7_centre,
    window_select,
    window_edges,
    window_logic,
    screens,
    windowed,
    cgwsel,
    cgadsub,
    fixed_colour,
    setini,
});

/// A pending write to a picture register that actually changes [`Registers`].
#[derive(Clone, Copy, Debug)]
pub enum PendingWrite {
    /// A single byte field on `reg`.
    Byte(u8, u8),
    /// A 16-bit scroll register (`hofs` or `vofs`), and optionally its paired mode 7 scroll.
    Scroll { layer: usize, vertical: bool, value: u16, m7: Option<(usize, i16)> },
    /// A mode 7 matrix element ($211B-$211E).
    Matrix(usize, i16),
    /// A mode 7 centre coordinate ($211F-$2120).
    Centre(usize, i16),
    /// Fixed colour ($2132).
    FixedColour(u16),
}

impl Registers {
    /// Whether they can be like this: they were loaded. Those that are not here have all values.
    pub fn is_sane(&self) -> bool {
        let is_13_bits = |&value: &i16| (-0x1000..0x1000).contains(&value);
        self.tiles.iter().all(|&tiles| tiles < 0x10)
            && self.hofs.iter().chain(&self.vofs).all(|&scroll| scroll < 0x400)
            && self.m7_scroll.iter().chain(&self.m7_centre).all(is_13_bits)
            && self.fixed_colour < 0x8000
    }

    /// The registers at power-on. fullsnes, "SNES I/O Map" has forced blank, BGMODE's low
    /// four bits set, M7A and M7B as -1, and SETINI as 0. It does not know the others,
    /// which are 0 here (a guess).
    pub fn power_on() -> Self {
        Registers {
            inidisp: 0x80,
            obsel: 0,
            bgmode: 0x0F,
            mosaic: 0,
            bgsc: [0; 4],
            tiles: [0; 4],
            hofs: [0; 4],
            vofs: [0; 4],
            m7sel: 0,
            matrix: [-1, -1, 0, 0],
            m7_scroll: [0; 2],
            m7_centre: [0; 2],
            window_select: [0; 3],
            window_edges: [0; 4],
            window_logic: [0; 2],
            screens: [0; 2],
            windowed: [0; 2],
            cgwsel: 0,
            cgadsub: 0,
            fixed_colour: 0,
            setini: 0,
        }
    }

    /// Updates `latches` for writing `value` to `reg`, and returns `Some` only if the write
    /// changes `self`. Call [`Registers::apply`] after catching up.
    #[inline]
    pub fn prepare_write(&self, reg: u8, value: u8, latches: &mut Latches) -> Option<PendingWrite> {
        let index = usize::from(reg);
        match reg {
            0x00 => (self.inidisp != value).then_some(PendingWrite::Byte(reg, value)),
            0x01 => (self.obsel != value).then_some(PendingWrite::Byte(reg, value)),
            0x05 => (self.bgmode != value).then_some(PendingWrite::Byte(reg, value)),
            0x06 => (self.mosaic != value).then_some(PendingWrite::Byte(reg, value)),
            0x07..=0x0A => {
                (self.bgsc[index - 0x07] != value).then_some(PendingWrite::Byte(reg, value))
            }
            0x0B | 0x0C => {
                let layer = (index - 0x0B) * 2;
                let changed =
                    self.tiles[layer] != (value & 0x0F) || self.tiles[layer + 1] != (value >> 4);
                changed.then_some(PendingWrite::Byte(reg, value))
            }
            0x0D..=0x14 => {
                let m7 = if reg < 0x0F {
                    let axis = index - 0x0D;
                    let m7_val = signed_13(latches.mode7(value));
                    Some((axis, m7_val))
                } else {
                    None
                };
                let layer = (index - 0x0D) / 2;
                let vertical = reg & 1 == 0;
                let scroll = if !vertical {
                    latches.horizontal(value) & 0x3FF
                } else {
                    latches.vertical(value) & 0x3FF
                };
                let old_scroll = if vertical { self.vofs[layer] } else { self.hofs[layer] };
                let m7_changed = m7.is_some_and(|(axis, v)| self.m7_scroll[axis] != v);
                (old_scroll != scroll || m7_changed).then_some(PendingWrite::Scroll {
                    layer,
                    vertical,
                    value: scroll,
                    m7,
                })
            }
            0x1A => (self.m7sel != value).then_some(PendingWrite::Byte(reg, value)),
            0x1B..=0x1E => {
                let idx = index - 0x1B;
                let v = latches.mode7(value).cast_signed();
                (self.matrix[idx] != v).then_some(PendingWrite::Matrix(idx, v))
            }
            0x1F | 0x20 => {
                let idx = index - 0x1F;
                let v = signed_13(latches.mode7(value));
                (self.m7_centre[idx] != v).then_some(PendingWrite::Centre(idx, v))
            }
            0x23..=0x25 => (self.window_select[index - 0x23] != value)
                .then_some(PendingWrite::Byte(reg, value)),
            0x26..=0x29 => {
                (self.window_edges[index - 0x26] != value).then_some(PendingWrite::Byte(reg, value))
            }
            0x2A | 0x2B => {
                (self.window_logic[index - 0x2A] != value).then_some(PendingWrite::Byte(reg, value))
            }
            0x2C | 0x2D => {
                (self.screens[index - 0x2C] != value).then_some(PendingWrite::Byte(reg, value))
            }
            0x2E | 0x2F => {
                (self.windowed[index - 0x2E] != value).then_some(PendingWrite::Byte(reg, value))
            }
            0x30 => (self.cgwsel != value).then_some(PendingWrite::Byte(reg, value)),
            0x31 => (self.cgadsub != value).then_some(PendingWrite::Byte(reg, value)),
            0x32 => {
                let mut fixed = self.fixed_colour;
                let level = u16::from(value & 0x1F);
                if value & 0x20 != 0 {
                    fixed = (fixed & !0x001F) | level;
                }
                if value & 0x40 != 0 {
                    fixed = (fixed & !0x03E0) | (level << 5);
                }
                if value & 0x80 != 0 {
                    fixed = (fixed & !0x7C00) | (level << 10);
                }
                (self.fixed_colour != fixed).then_some(PendingWrite::FixedColour(fixed))
            }
            0x33 => (self.setini != value).then_some(PendingWrite::Byte(reg, value)),
            _ => None,
        }
    }

    /// Applies a change prepared by [`Registers::prepare_write`].
    #[inline]
    pub fn apply(&mut self, change: PendingWrite) {
        match change {
            PendingWrite::Byte(reg, value) => {
                let index = usize::from(reg);
                match reg {
                    0x00 => self.inidisp = value,
                    0x01 => self.obsel = value,
                    0x05 => self.bgmode = value,
                    0x06 => self.mosaic = value,
                    0x07..=0x0A => self.bgsc[index - 0x07] = value,
                    0x0B | 0x0C => {
                        let layer = (index - 0x0B) * 2;
                        self.tiles[layer] = value & 0x0F;
                        self.tiles[layer + 1] = value >> 4;
                    }
                    0x1A => self.m7sel = value,
                    0x23..=0x25 => self.window_select[index - 0x23] = value,
                    0x26..=0x29 => self.window_edges[index - 0x26] = value,
                    0x2A | 0x2B => self.window_logic[index - 0x2A] = value,
                    0x2C | 0x2D => self.screens[index - 0x2C] = value,
                    0x2E | 0x2F => self.windowed[index - 0x2E] = value,
                    0x30 => self.cgwsel = value,
                    0x31 => self.cgadsub = value,
                    0x33 => self.setini = value,
                    _ => {}
                }
            }
            PendingWrite::Scroll { layer, vertical, value, m7 } => {
                if let Some((axis, v)) = m7 {
                    self.m7_scroll[axis] = v;
                }
                if vertical {
                    self.vofs[layer] = value;
                } else {
                    self.hofs[layer] = value;
                }
            }
            PendingWrite::Matrix(idx, value) => self.matrix[idx] = value,
            PendingWrite::Centre(idx, value) => self.m7_centre[idx] = value,
            PendingWrite::FixedColour(value) => self.fixed_colour = value,
        }
    }

    /// Writes a register. Those of the memory ports are not here, and do nothing.
    #[cfg(test)]
    pub fn write(&mut self, reg: u8, value: u8, latches: &mut Latches) {
        if let Some(change) = self.prepare_write(reg, value, latches) {
            self.apply(change);
        }
    }

    /// Whether the screen is off.
    pub fn forced_blank(&self) -> bool {
        self.inidisp & 0x80 != 0
    }

    /// The background mode, 0 to 7.
    pub fn mode(&self) -> usize {
        usize::from(self.bgmode & 7)
    }

    /// Whether the mode draws its backgrounds with 512 pixels in a line.
    pub fn hires_mode(&self) -> bool {
        matches!(self.mode(), 5 | 6)
    }

    /// Whether the line has 512 pixels, through the mode or pseudo-hires.
    pub fn hires(&self) -> bool {
        self.hires_mode() || self.setini & 8 != 0
    }

    /// Whether the picture is interlaced.
    pub fn interlace(&self) -> bool {
        self.setini & 1 != 0
    }

    /// Whether objects are drawn with half of their lines in each field.
    pub fn object_interlace(&self) -> bool {
        self.setini & 2 != 0
    }

    /// Whether the picture has 239 lines.
    pub fn overscan(&self) -> bool {
        self.setini & 4 != 0
    }

    /// Whether mode 7 has its second layer.
    pub fn extbg(&self) -> bool {
        self.mode() == 7 && self.setini & 0x40 != 0
    }

    /// Whether BG1's pixels are colours and not palette entries. Only layers with 256
    /// colours have this.
    pub fn direct_colour(&self) -> bool {
        self.cgwsel & 1 != 0 && matches!(self.mode(), 3 | 4 | 7)
    }

    /// The width and height of a layer's mosaic blocks, if it has them. 1 is possible, and
    /// is not the same as no mosaic in modes 5 and 6.
    pub fn mosaic_size(&self, layer: usize) -> Option<usize> {
        (self.mosaic & (1 << layer) != 0).then_some(usize::from(self.mosaic >> 4) + 1)
    }
}

impl Latches {
    /// The value of a register of mode 7 after a write.
    fn mode7(&mut self, value: u8) -> u16 {
        let word = u16::from_le_bytes([self.mode7, value]);
        self.mode7 = value;
        word
    }

    /// The value of a horizontal scroll after a write: its lowest three bits are from the
    /// last write to a horizontal scroll, and not from the last one to any scroll.
    ///
    /// SNESdev Wiki, "PPU registers" and Super Famicom Development Wiki, "Registers" have
    /// this. fullsnes has an older rule, where the three bits are from the register itself.
    fn horizontal(&mut self, value: u8) -> u16 {
        let word = u16::from_le_bytes([(self.scroll & !7) | (self.scroll_x & 7), value]);
        self.scroll = value;
        self.scroll_x = value;
        word
    }

    /// The value of a vertical scroll after a write.
    fn vertical(&mut self, value: u8) -> u16 {
        let word = u16::from_le_bytes([self.scroll, value]);
        self.scroll = value;
        word
    }
}

/// Extends the sign of a value with 13 bits.
fn signed_13(value: u16) -> i16 {
    (value << 3).cast_signed() >> 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(regs: &mut Registers, latches: &mut Latches, writes: &[(u8, u8)]) {
        for &(reg, value) in writes {
            regs.write(reg, value, latches);
        }
    }

    #[test]
    fn scrolls_are_written_low_byte_first() {
        let (mut regs, mut latches) = (Registers::power_on(), Latches::default());
        write(&mut regs, &mut latches, &[(0x11, 0x5A), (0x11, 0x03), (0x14, 0xA5), (0x14, 0x02)]);
        assert_eq!(regs.hofs, [0, 0, 0x35A & 0x3FF, 0]);
        assert_eq!(regs.vofs, [0, 0, 0, 0x2A5]);
    }

    #[test]
    fn the_two_latches_of_the_scrolls_mix_as_documented() {
        let (mut regs, mut latches) = (Registers::power_on(), Latches::default());
        // The vertical write changes one latch only, so the low three bits of the next
        // horizontal value are those of the horizontal write before it.
        write(&mut regs, &mut latches, &[(0x0F, 0xFD), (0x10, 0x42), (0x0F, 0x01)]);
        assert_eq!(regs.hofs[1], 0x100 | 0x40 | 5);
        assert_eq!(regs.vofs[1], 0x2FD);
    }

    #[test]
    fn the_first_scroll_also_writes_mode_7s_own() {
        let (mut regs, mut latches) = (Registers::power_on(), Latches::default());
        write(&mut regs, &mut latches, &[(0x1B, 0x34), (0x0D, 0x1F)]);
        assert_eq!(regs.m7_scroll[0], -0xCC);
        assert_eq!(regs.hofs[0], 0x300);
        // Both scrolls share mode 7's latch, with the matrix too.
        write(&mut regs, &mut latches, &[(0x1C, 0x80), (0x1F, 0x0F)]);
        assert_eq!(regs.matrix[1], 0x801Fu16.cast_signed());
        assert_eq!(regs.m7_centre[0], 0xF80);
    }

    #[test]
    fn the_fixed_colour_changes_only_in_the_chosen_channels() {
        let (mut regs, mut latches) = (Registers::power_on(), Latches::default());
        write(&mut regs, &mut latches, &[(0x32, 0xFF), (0x32, 0x21), (0x32, 0x42), (0x32, 0x83)]);
        assert_eq!(regs.fixed_colour, 1 | (2 << 5) | (3 << 10));
    }
}
