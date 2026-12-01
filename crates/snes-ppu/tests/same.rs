//! The same accesses give the same results in every way that the PPU can run. The exact
//! one draws dot by dot, looks for objects one by one, and catches up at each access.

mod common;

use common::{Random, Shown};
use snes_ppu::{Beam, Ppu, Region};

/// The ways to run. Each gets the same accesses.
struct Ways {
    lazy: Ppu,
    exact: Ppu,
    /// Catches up at random moments.
    restless: Ppu,
    /// Has no picture.
    headless: Ppu,
    /// The same, with the exact search for objects.
    headless_exact: Ppu,
    /// Often goes on in another PPU, that still has what it found ahead for other states.
    copied: Ppu,
    /// That other PPU.
    spare: Ppu,
}

/// How often things happened, so that the test cannot check nothing.
#[derive(Debug, Default)]
struct Seen {
    pixels_by_mode: [usize; 8],
    hires: usize,
    interlaced: usize,
    overscan: usize,
    range_over: usize,
    time_over: usize,
    copies: usize,
    writes_in_lines: usize,
}

impl Ways {
    fn new(region: Region) -> Self {
        let ppu = Ppu::new(region);
        let mut ways = Ways {
            lazy: ppu.clone(),
            exact: ppu.clone(),
            restless: ppu.clone(),
            headless: ppu.clone(),
            headless_exact: ppu.clone(),
            copied: ppu.clone(),
            spare: ppu,
        };
        ways.exact.set_exact(true);
        ways.headless.set_picture(false);
        ways.headless_exact.set_picture(false);
        ways.headless_exact.set_exact(true);
        ways
    }

    fn all(&mut self) -> [&mut Ppu; 6] {
        [
            &mut self.lazy,
            &mut self.exact,
            &mut self.restless,
            &mut self.headless,
            &mut self.headless_exact,
            &mut self.copied,
        ]
    }

    fn write(&mut self, reg: u8, value: u8, at: Beam) {
        for ppu in self.all() {
            ppu.write(reg, value, at);
        }
    }

    fn read(&mut self, reg: u8, at: Beam) -> u8 {
        let values = self.all().map(|ppu| ppu.read(reg, at, 0x5A));
        assert_eq!(values, [values[0]; 6], "$21{reg:02X} at {at:?}");
        values[0]
    }

    /// Catches up in all ways and compares everything.
    fn compare(&mut self, at: Beam) {
        for ppu in self.all() {
            ppu.catch_up(at);
        }
        assert!(self.lazy == self.exact, "lazy and exact at {at:?}");
        assert!(self.lazy == self.restless, "lazy and restless at {at:?}");
        assert!(self.lazy == self.copied, "lazy and copied at {at:?}");
        assert!(self.lazy.hardware() == self.headless.hardware(), "headless at {at:?}");
        assert!(
            self.lazy.hardware() == self.headless_exact.hardware(),
            "headless and exact at {at:?}"
        );
    }
}

/// A value for a register that often does something interesting.
fn value_for(random: &mut Random, reg: u8) -> u8 {
    match reg {
        // The screen is mostly on, and mostly bright.
        0x00 => match random.below(8) {
            0 => random.byte(),
            1 => random.byte() & 0x0F,
            _ => 0x0F,
        },
        0x2C | 0x2D => random.byte() | random.byte(),
        // Mode 7's map is 1024 pixels wide. Small numbers are in it.
        0x1B..=0x20 if random.once_in(2) => random.byte() & 3,
        0x33 if random.once_in(2) => random.byte() & 0x4B,
        _ => random.byte(),
    }
}

/// Fills the memories with the screen off. VRAM's tiles are sparse, so that the layers
/// behind can be seen too, and there are many objects on some lines.
fn fill(ways: &mut Ways, random: &mut Random, at: Beam) {
    ways.write(0x00, 0x80, at);
    ways.write(0x15, 0x80, at);
    ways.write(0x16, 0, at);
    ways.write(0x17, 0, at);
    let sparse = random.below(3);
    for _ in 0..0x8000 {
        let mut word = random.next() as u16;
        for _ in 0..sparse {
            word &= random.next() as u16;
        }
        ways.write(0x18, word as u8, at);
        ways.write(0x19, (word >> 8) as u8, at);
    }
    ways.write(0x21, 0, at);
    for _ in 0..512 {
        ways.write(0x22, random.byte(), at);
    }
    ways.write(0x02, 0, at);
    ways.write(0x03, 0, at);
    let spread = [8, 64, 256][random.below(3) as usize];
    let top = random.byte();
    for _ in 0..128 {
        let x = if random.once_in(12) { 0 } else { random.byte() };
        ways.write(0x04, x, at);
        ways.write(0x04, top.wrapping_add(random.below(spread) as u8), at);
        ways.write(0x04, random.byte(), at);
        ways.write(0x04, random.byte(), at);
    }
    for _ in 0..32 {
        let byte = random.byte() & random.byte();
        ways.write(0x04, byte, at);
    }
}

fn run(region: Region, seed: u64, frames: usize, seen: &mut Seen) {
    let mut random = Random(seed);
    let mut ways = Ways::new(region);
    for frame in 0..frames {
        if frame > 0 {
            for ppu in ways.all() {
                ppu.start_frame();
            }
        }
        if frame % 4 == 0 {
            fill(&mut ways, &mut random, Beam::new(0, 8));
        }
        let setup = Beam::new(0, 100 + random.below(1000) as u16);
        for reg in
            (0x01..=0x33).filter(|reg| !matches!(reg, 0x02..=0x04 | 0x15..=0x19 | 0x21 | 0x22))
        {
            let value = value_for(&mut random, reg);
            ways.write(reg, value, setup);
        }
        let mode = (frame % 8) as u8;
        let bgmode = (random.byte() & 0xF8) | mode;
        ways.write(0x05, bgmode, setup);
        ways.write(0x00, 0x0F, setup);

        // Some frames have few accesses, so that many lines are caught up with at once.
        let accesses = [0, 3, 30, 300][random.below(4) as usize];
        let mut moments: Vec<(u16, u16)> = (0..accesses)
            .map(|_| {
                let lines = [242, 262][random.below(2) as usize];
                let clocks = [120, 1364][random.below(2) as usize];
                (random.below(lines) as u16, random.below(clocks) as u16)
            })
            .filter(|&(line, clock)| line > 0 || clock > setup.clock)
            .collect();
        moments.sort_unstable();
        for (line, clock) in moments {
            let at = Beam::new(line, clock);
            match random.below(12) {
                0..=6 => {
                    let reg = random.below(0x34) as u8;
                    // The mode mostly stays as it is.
                    let value = match reg {
                        0x05 if !random.once_in(8) => bgmode,
                        _ => value_for(&mut random, reg),
                    };
                    ways.write(reg, value, at);
                    seen.writes_in_lines += usize::from((1..225).contains(&line) && clock < 1112);
                }
                7..=8 => {
                    let reg = 0x34 + random.below(12) as u8;
                    let value = ways.read(reg, at);
                    if reg == 0x3E {
                        seen.range_over += usize::from(value & 0x40 != 0);
                        seen.time_over += usize::from(value & 0x80 != 0);
                    }
                }
                9 => {
                    ways.read(random.below(0x34) as u8, at);
                    let high = random.once_in(2);
                    for ppu in ways.all() {
                        ppu.set_latch_pin(high, at);
                    }
                }
                10 => ways.restless.catch_up(at),
                _ => {
                    ways.spare.load(&ways.copied);
                    assert!(ways.spare == ways.copied);
                    std::mem::swap(&mut ways.spare, &mut ways.copied);
                    seen.copies += 1;
                    if random.once_in(6) {
                        ways.compare(at);
                    }
                }
            }
        }

        let end = Beam::new(261, 1363);
        ways.compare(end);
        let picture = ways.lazy.picture();
        seen.hires += usize::from(picture.width == 512);
        seen.interlaced += usize::from(picture.interlaced);
        seen.overscan += usize::from(picture.height.is_multiple_of(239));
        let shown = Shown::of(&ways.lazy);
        let different = shown.rows.iter().flatten().collect::<std::collections::HashSet<_>>();
        seen.pixels_by_mode[usize::from(mode)] += different.len();
    }
}

#[test]
fn random_accesses_give_the_same_in_every_way_to_run() {
    let mut seen = Seen::default();
    run(Region::Ntsc, 0x1234_5678_9ABC_DEF1, 48, &mut seen);
    run(Region::Pal, 0x0F0F_1234_5555_AAA1, 24, &mut seen);
    println!("{seen:?}");
    assert!(seen.pixels_by_mode.iter().all(|&colours| colours > 300), "{seen:?}");
    assert!(seen.hires > 10 && seen.interlaced > 5 && seen.overscan > 5, "{seen:?}");
    assert!(seen.range_over > 5 && seen.time_over > 5, "{seen:?}");
    assert!(seen.copies > 100 && seen.writes_in_lines > 500, "{seen:?}");
}
