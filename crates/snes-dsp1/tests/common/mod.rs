//! What the tests share. The main processor here waits for the status, as a careful game does.
#![allow(dead_code)]

use snes_dsp1::{Dsp1, Port};

/// Numbers that are the same in each run (SplitMix64).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn word(&mut self) -> i16 {
        self.next() as i16
    }

    pub fn words<const N: usize>(&mut self) -> [i16; N] {
        std::array::from_fn(|_| self.word())
    }
}

/// The values at which something special can happen.
pub const EDGES: [i16; 9] = [i16::MIN, -32767, -0x4000, -1, 0, 1, 0x4000, 32766, i16::MAX];

/// A chip and the time.
pub struct Console {
    pub chip: Dsp1,
    pub clock: u64,
}

impl Console {
    pub fn new() -> Self {
        Self { chip: Dsp1::new(), clock: 0 }
    }

    pub fn wait(&mut self) {
        while self.chip.read(Port::Status, self.clock) & 0x80 == 0 {
            self.clock += 1;
        }
    }

    pub fn write(&mut self, byte: u8) {
        self.wait();
        self.chip.write(Port::Data, byte, self.clock);
    }

    pub fn read(&mut self) -> u8 {
        self.wait();
        self.chip.read(Port::Data, self.clock)
    }

    pub fn write_word(&mut self, word: i16) {
        for byte in word.to_le_bytes() {
            self.write(byte);
        }
    }

    pub fn read_word(&mut self) -> i16 {
        i16::from_le_bytes([self.read(), self.read()])
    }

    pub fn command<const N: usize>(&mut self, opcode: u8, inputs: &[i16]) -> [i16; N] {
        self.write(opcode);
        for &word in inputs {
            self.write_word(word);
        }
        std::array::from_fn(|_| self.read_word())
    }
}
