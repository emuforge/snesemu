//! Reading groups of bits from the ROM: $2258 to $225B, $230C and $230D. From fullsnes, "SA-1
//! Variable-Length Bit Processing".
//!
//! The port gives the 16 bits from the current place on, whatever the length is, with the first one
//! as the lowest. A write to $225B goes to the start of a byte. After that, each step goes on by
//! the length. These are guesses, as it asks or does not say:
//!
//! - **The address is a place in the ROM,** and the blocks of $2220 to $2223 do not matter. It says
//!   "probably".
//! - **In fixed mode, a write to VBD is a step, by its new length. In the other mode, it is not.**
//!   fullsnes says "reportedly always", but that it "should" be so.
//! - In the other mode, a read of $230D is a step. It does not know whether $230C or $230D does it.
//! - Reading takes no time.

use forge_state::state_struct;

use crate::map;

/// 24 bits of bytes.
const PLACES: u32 = 1 << 27;
/// The ROM's 8 MB.
const ROM: u32 = 0x80_0000;
/// The bit of VBD that makes reads go on.
const BY_READING: u8 = 0x80;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bits {
    /// VBD and VDA.
    control: u8,
    address: [u8; 3],
    /// The current place, in bits.
    place: u32,
}
state_struct!(Bits { control, address, place });

impl Bits {
    /// Whether it can be like this: it was loaded.
    pub(crate) fn is_sane(&self) -> bool {
        self.place < PLACES
    }

    fn step(&mut self) {
        let length = match self.control & 0x0F {
            0 => 16,
            length => u32::from(length),
        };
        self.place = (self.place + length) % PLACES;
    }

    /// Writes $2258 to $225B.
    pub(crate) fn write(&mut self, register: u16, value: u8) {
        match register {
            0x2258 => {
                self.control = value;
                if value & BY_READING == 0 {
                    self.step();
                }
            }
            0x2259..=0x225B => {
                self.address[usize::from(register - 0x2259)] = value;
                if register == 0x225B {
                    let [low, middle, high] = self.address;
                    self.place = u32::from_le_bytes([low, middle, high, 0]) * 8;
                }
            }
            _ => {}
        }
    }

    /// Reads $230C or $230D.
    pub(crate) fn read(&mut self, register: u16, rom: &[u8]) -> u8 {
        let first = self.place / 8 + u32::from(register & 1);
        let [low, high] = [first, first + 1].map(|at| map::rom_byte(rom, at % ROM));
        let value = (u16::from_le_bytes([low, high]) >> (self.place % 8)) as u8;
        if register & 1 != 0 && self.control & BY_READING != 0 {
            self.step();
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bits: &mut Bits, rom: &[u8]) -> u16 {
        let low = bits.read(0x230C, rom);
        // It can be read again.
        assert_eq!(bits.read(0x230C, rom), low);
        u16::from_le_bytes([low, bits.read(0x230D, rom)])
    }

    /// 16 bits from a place on, one at a time.
    fn reference(rom: &[u8], place: usize) -> u16 {
        let bit = |at: usize| u16::from(rom[at / 8 % rom.len()] >> (at % 8) & 1);
        (0..16).map(|index| bit(place + index) << index).sum()
    }

    #[test]
    fn groups_of_any_length_are_read_one_after_the_other() {
        let mut seed = 77_u32;
        let mut random = move || {
            seed = seed.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
            (seed >> 12) as usize
        };
        let rom: Vec<u8> = (0..0x1_0000).map(|_| random() as u8).collect();
        for by_reading in [false, true] {
            let mode = if by_reading { BY_READING } else { 0 };
            let mut bits = Bits::default();
            for _ in 0..500 {
                let start = random() % 0x100_0000;
                // The length is written first, so that it is no step.
                bits.write(0x2258, mode | random() as u8 & 0x0F);
                for (index, register) in (0x2259..0x225C).enumerate() {
                    bits.write(register, (start >> (8 * index)) as u8);
                }
                // The ROM repeats, and 24 bits are twice its 8 MB, so the remainder is the same.
                let mut place = start % rom.len() * 8;
                for _ in 0..200 {
                    assert_eq!(read(&mut bits, &rom), reference(&rom, place));
                    let length = random() & 0x0F;
                    let step = if length == 0 { 16 } else { length };
                    if by_reading {
                        // That read was a step, by the length from before.
                        let before = usize::from(bits.control & 0x0F);
                        place += if before == 0 { 16 } else { before };
                    } else {
                        place += step;
                    }
                    bits.write(0x2258, mode | length as u8 | random() as u8 & 0x70);
                }
            }
        }
    }

    #[test]
    fn it_reads_the_end_of_any_rom_and_none_at_all() {
        let mut bits = Bits { place: PLACES - 1, ..Bits::default() };
        for rom in [&[][..], &[1], &[1, 2, 3]] {
            for _ in 0..20 {
                bits.write(0x2258, 0x0D);
                read(&mut bits, rom);
                assert!(bits.place < PLACES);
            }
        }
    }
}
