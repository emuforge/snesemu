//! The OBC1, which helps a game to write its sprites ("OBJ"). One game has it.
//!
//! **All of it is from fullsnes,** "SNES Cart OBC1". The cartridge has 8 KB of RAM at $6000-$7FFF. The
//! chip has eight registers at its end, and a table for sprites in the RAM, as OAM has it: four bytes
//! for each of 128 sprites, and then two bits for each. It changes these two bits without the game
//! having to take the others out of their byte and put them back.
//!
//! | Register | |
//! |---|---|
//! | $7FF0-$7FF3 | the four bytes of the chosen sprite, in the RAM |
//! | $7FF4 | its two bits, in the RAM. A write changes only these. A read gives their whole byte, which fullsnes has with "reportedly" |
//! | $7FF5 | bit 0: where the table is: 0 for $7C00, and 1 for $7800 |
//! | $7FF6 | bits 0-6: which sprite is chosen |
//! | $7FF7 | not known. It keeps what was written |
//!
//! **Guesses:** $7FF5-$7FF7 give back what was written, and are 0 at power-on and after a reset. All
//! eight registers are there instead of the RAM behind them. The chip needs no time. The RAM is always
//! there: fullsnes says with a question mark that bits 5 and 7 of $7FF6 "reportedly" turn on a part of it.
#![forbid(unsafe_code)]

use forge_state::{StateIo, Stateful};

/// The first register, as an address of the RAM.
const REGISTERS: usize = 0x1FF0;
/// How much RAM there is.
pub const RAM: usize = 0x2000;
/// Where the two bits of each sprite are in the table.
const BITS: usize = 0x200;

/// All of the chip's state, without the RAM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Obc1 {
    /// $7FF5-$7FF7.
    registers: [u8; 3],
}

/// What an address of the RAM is.
enum Place {
    /// A byte of the RAM.
    Ram(usize),
    /// The two bits of a sprite: their byte in the RAM, and the first bit.
    Bits(usize, u8),
    Register(usize),
}

impl Obc1 {
    /// The chip as it is turned on.
    #[must_use]
    pub const fn new() -> Self {
        Self { registers: [0; 3] }
    }

    /// The reset button.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn place(&self, at: usize) -> Place {
        let at = at % RAM;
        let table = if self.registers[0] & 1 == 0 { 0x1C00 } else { 0x1800 };
        let sprite = usize::from(self.registers[1] & 0x7F);
        match at.checked_sub(REGISTERS) {
            Some(byte @ 0..=3) => Place::Ram(table + sprite * 4 + byte),
            Some(4) => Place::Bits(table + BITS + sprite / 4, sprite as u8 % 4 * 2),
            Some(register @ 5..=7) => Place::Register(register - 5),
            _ => Place::Ram(at),
        }
    }

    /// Reads a byte at `at` from $6000 on. `ram` has [`RAM`] bytes; any that are missing read as 0.
    #[must_use]
    pub fn read(&self, at: usize, ram: &[u8]) -> u8 {
        match self.place(at) {
            Place::Ram(at) | Place::Bits(at, _) => ram.get(at).copied().unwrap_or(0),
            Place::Register(register) => self.registers[register],
        }
    }

    /// Writes a byte there.
    pub fn write(&mut self, at: usize, value: u8, ram: &mut [u8]) {
        match self.place(at) {
            Place::Ram(at) => {
                if let Some(byte) = ram.get_mut(at) {
                    *byte = value;
                }
            }
            Place::Bits(at, bit) => {
                if let Some(byte) = ram.get_mut(at) {
                    *byte = *byte & !(3 << bit) | (value & 3) << bit;
                }
            }
            Place::Register(register) => self.registers[register] = value,
        }
    }
}

impl Stateful for Obc1 {
    /// All of it, as the section `OBC1`.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"OBC1", 1, |io, _| self.registers.state(io));
    }
}
