//! Tiles that were found for one line are only used for others that have the same ones.

mod common;

use common::{Random, Shown, load, save};
use snes_ppu::{Beam, Ppu, Region};

/// Both ways to draw. The exact one keeps nothing.
struct Both {
    /// Draws whole lines, and keeps tiles.
    kept: Ppu,
    exact: Ppu,
    /// Kept tiles of another time.
    spare: Ppu,
}

impl Both {
    fn write(&mut self, reg: u8, value: u8, at: Beam) {
        self.kept.write(reg, value, at);
        self.exact.write(reg, value, at);
    }

    fn write_word(&mut self, reg: u8, word: u16, at: Beam) {
        for byte in word.to_le_bytes() {
            self.write(reg, byte, at);
        }
    }

    /// Writes some words of VRAM with the screen off.
    fn vram(&mut self, random: &mut Random, count: u64, at: Beam) {
        self.write(0x00, 0x80, at);
        self.write(0x15, 0x80, at);
        for _ in 0..count {
            let address = random.next() as u16;
            let [low, high] = address.to_le_bytes();
            self.write(0x16, low, at);
            self.write(0x17, high, at);
            // Most of VRAM stays empty, so that there are tiles without pixels, which a
            // change can fill. Most of the map also has tile 0.
            let word = if random.once_in(3) { 0 } else { random.next() as u16 };
            self.write(0x18, word as u8, at);
            if random.once_in(2) {
                self.write(0x19, (word >> 8) as u8, at);
            }
        }
        self.write(0x00, 0x0F, at);
    }
}

/// A value of a register that decides about tiles.
fn change(both: &mut Both, random: &mut Random, at: Beam) {
    let layer = random.below(4) as u8;
    match random.below(16) {
        // The size of tiles, and the mode.
        0 => both.write(0x05, random.byte() & 0xF7, at),
        // Mosaic, mostly of one pixel.
        1 => both.write(0x06, random.byte() & [0x0F, 0x3F][random.below(2) as usize], at),
        2 => both.write(0x07 + layer, random.byte(), at),
        3 => both.write(0x0B + layer % 2, random.byte(), at),
        // Scrolling, from a little to a lot.
        4..=7 => {
            let most = [4, 64, 0x400][random.below(3) as usize];
            both.write_word(0x0D + random.below(8) as u8, random.below(most) as u16, at);
        }
        8 => both.write(0x23 + random.below(3) as u8, random.byte(), at),
        9 => both.write(0x26 + random.below(4) as u8, random.byte(), at),
        10 => both.write(0x2C + random.below(2) as u8, random.byte() | random.byte(), at),
        11 => both.write(0x2E + random.below(2) as u8, random.byte(), at),
        12 => both.write(0x30, random.byte(), at),
        13 => both.write(0x31, random.byte(), at),
        14 => both.write_word(0x32, random.next() as u16, at),
        _ => both.write(0x33, random.byte() & 0x4B, at),
    }
}

#[test]
fn kept_tiles_never_differ_from_those_that_are_read_for_each_dot() {
    let mut random = Random(0x7711_2233_4455_6677);
    let mut colours = std::collections::HashSet::new();
    let mut loaded = 0;
    for _ in 0..40 {
        let ppu = Ppu::new(Region::Ntsc);
        let mut both = Both { kept: ppu.clone(), exact: ppu.clone(), spare: ppu };
        both.exact.set_exact(true);
        let start = Beam::new(0, 0);
        for number in 0..=255 {
            both.write(0x21, number, start);
            both.write_word(0x22, random.next() as u16 & 0x7FFF, start);
        }
        for _ in 0..60 {
            change(&mut both, &mut random, start);
        }
        // The layers' maps and tiles are in the first 8K words, so that they share some.
        let count = [100, 1000, 10_000][random.below(3) as usize];
        both.vram(&mut random, count, start);
        both.write(0x05, random.below(8) as u8 | (random.byte() & 0xF0), start);
        both.write(0x2C, 0x0F | random.byte(), start);

        for frame in 0..3 {
            if frame > 0 {
                both.kept.start_frame();
                both.exact.start_frame();
            }
            let mut line = random.below(20) as u16;
            while line < 225 {
                // In H-blank, or anywhere in the line.
                let clock = if random.once_in(4) { random.below(1364) } else { 1200 };
                let at = Beam::new(line, clock as u16);
                match random.below(8) {
                    0 | 1 => {
                        let count = 1 + random.below(40);
                        both.vram(&mut random, count, at);
                    }
                    2 => {
                        // Another PPU goes on, which has tiles of an older state.
                        if random.once_in(2) {
                            both.spare.load(&both.kept);
                        } else {
                            let state = save(&mut both.kept);
                            load(&mut both.spare, &state).unwrap();
                            assert!(save(&mut both.spare) == state);
                        }
                        std::mem::swap(&mut both.kept, &mut both.spare);
                        loaded += 1;
                    }
                    _ => change(&mut both, &mut random, at),
                }
                line += 1 + random.below(12) as u16;
            }
            let end = Beam::new(261, 1363);
            both.kept.catch_up(end);
            both.exact.catch_up(end);
            assert!(both.kept.hardware() == both.exact.hardware());
            // A state has no finished picture, so only this one is compared.
            assert!(Shown::of(&both.kept) == Shown::of(&both.exact));
            colours.extend(both.kept.picture().pixels.iter().copied());
        }
    }
    assert!(colours.len() > 1000 && loaded > 100, "{} {loaded}", colours.len());
}
