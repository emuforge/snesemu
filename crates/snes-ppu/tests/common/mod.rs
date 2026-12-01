//! What several tests use. Not all of them use all of it.
#![allow(dead_code)]

use forge_state::{StateIo, Stateful};
use snes_ppu::{Beam, Ppu, Region};

/// Numbers that look random, and are the same each time (xorshift).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    /// A number below `limit`.
    pub fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    pub fn byte(&mut self) -> u8 {
        self.next() as u8
    }

    /// Whether something that happens once in `times` does now.
    pub fn once_in(&mut self, times: u64) -> bool {
        self.below(times) == 0
    }
}

/// Where the tests set up a picture: at the start of line 0, with the screen off. This is
/// before the search for the objects of line 1, which finds none with the screen off.
pub const START: Beam = Beam::new(0, 0);

/// A colour from its red, green and blue, each 0 to 31.
pub const fn rgb(red: u16, green: u16, blue: u16) -> u16 {
    red | (green << 5) | (blue << 10)
}

/// A PPU whose memories are filled through its registers, as a program does it.
pub struct Bench {
    pub ppu: Ppu,
}

impl Bench {
    /// A PPU in line 0 of its first frame. The screen is off, and everything else is 0.
    /// Each colour of CGRAM is its own number, so that a colour says which entry it is.
    pub fn new() -> Self {
        Bench::with_region(Region::Ntsc)
    }

    pub fn with_region(region: Region) -> Self {
        let mut bench = Bench { ppu: Ppu::new(region) };
        bench.set(0x05, 0);
        for matrix in 0x1B..0x1F {
            bench.set_word(matrix, 0);
        }
        for number in 0..=255 {
            bench.colour(number, u16::from(number));
        }
        // All objects below the picture. Those of up to 32 lines do not go on at its top.
        bench.set(0x02, 0);
        bench.set(0x03, 0);
        for _ in 0..128 {
            for byte in [0, 224, 0, 0] {
                bench.set(0x04, byte);
            }
        }
        for _ in 0..32 {
            bench.set(0x04, 0);
        }
        bench
    }

    /// Writes a register at the start.
    pub fn set(&mut self, reg: u8, value: u8) {
        self.ppu.write(reg, value, START);
    }

    /// Writes both bytes of a register that is written twice.
    pub fn set_word(&mut self, reg: u8, value: u16) {
        for byte in value.to_le_bytes() {
            self.set(reg, byte);
        }
    }

    pub fn colour(&mut self, number: u8, colour: u16) {
        self.set(0x21, number);
        self.set_word(0x22, colour);
    }

    /// Writes words of VRAM from a word address on.
    pub fn vram(&mut self, address: u16, words: &[u16]) {
        self.set(0x15, 0x80);
        let [low, high] = address.to_le_bytes();
        self.set(0x16, low);
        self.set(0x17, high);
        for word in words {
            let [low, high] = word.to_le_bytes();
            self.set(0x18, low);
            self.set(0x19, high);
        }
    }

    /// Writes a tile with `planes` bits for each pixel. `pixel` gives the one at x and y.
    pub fn tile(&mut self, address: u16, planes: usize, pixel: impl Fn(usize, usize) -> u8) {
        let mut words = vec![0; planes * 4];
        for y in 0..8 {
            for x in 0..8 {
                for plane in 0..planes {
                    let bit = u16::from(pixel(x, y) >> plane & 1) << (7 - x);
                    words[plane / 2 * 8 + y] |= bit << (plane % 2 * 8);
                }
            }
        }
        self.vram(address, &words);
    }

    /// Writes an object, with its bit 8 of x and its size in `extra`.
    pub fn object(&mut self, number: u8, bytes: [u8; 4], extra: u8) {
        self.oam_address(u16::from(number) * 2);
        for byte in bytes {
            self.set(0x04, byte);
        }
        let place = 512 + usize::from(number / 4);
        let shift = number % 4 * 2;
        let others = self.ppu.oam()[place] & !(3 << shift);
        self.oam_address(256 + u16::from(number / 8));
        if number / 4 % 2 == 1 {
            let first = self.ppu.oam()[place - 1];
            self.set(0x04, first);
        }
        self.set(0x04, others | (extra << shift));
        self.oam_address(0);
    }

    pub fn oam_address(&mut self, word: u16) {
        let [low, high] = word.to_le_bytes();
        self.set(0x02, low);
        self.set(0x03, high);
    }

    /// Turns the screen on with full brightness, and gives the frame's picture.
    pub fn show(&mut self) -> Shown {
        self.set(0x00, 0x0F);
        self.finish()
    }

    /// Finishes the frame's picture.
    pub fn finish(&mut self) -> Shown {
        self.ppu.catch_up(Beam::new(self.ppu.vblank_line(), 0));
        Shown::of(&self.ppu)
    }
}

/// A copy of a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub rows: Vec<Vec<u16>>,
}

impl Shown {
    pub fn of(ppu: &Ppu) -> Self {
        let picture = ppu.picture();
        let rows = picture.pixels.chunks(picture.stride);
        Shown { rows: rows.map(|row| row[..picture.width].to_vec()).collect() }
    }

    /// The colour at x and y. Line 1 is the row 0.
    pub fn at(&self, x: usize, y: usize) -> u16 {
        self.rows[y][x]
    }
}

/// Saves a state. It does not catch up.
pub fn save(ppu: &mut Ppu) -> Vec<u8> {
    let mut io = StateIo::save();
    ppu.state(&mut io);
    io.into_bytes()
}

/// Loads a state, or says why it cannot be used.
pub fn load(ppu: &mut Ppu, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    ppu.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}
