//! A chip with a ROM and RAM of its own, for tests.
#![allow(dead_code, reason = "each test uses some of it")]

use snes_cx4::{Cx4, Rate, Work};

/// Where page 0 of the program is: at the start of the ROM.
pub const BASE: u32 = 0x00_8000;
pub const STOP: u16 = 0xFC00;

#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    pub chip: Cx4,
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub clock: u64,
}

impl Rig {
    /// A ROM of 2 MB with bytes that differ, and 8 KB of RAM.
    pub fn new() -> Self {
        let rom = (0..0x20_0000u32).map(|at| (at.wrapping_mul(0x9E37_79B1) >> 24) as u8).collect();
        let mut rig = Self { chip: Cx4::new(Rate::NTSC), rom, ram: vec![0; 0x2000], clock: 1000 };
        rig.set_long(0x7F49, BASE);
        // As the games have it: 4 waitstates, and no interrupts (fullsnes, "I/O Ports").
        rig.write(0x7F50, 0x44);
        rig.write(0x7F51, 0x01);
        rig
    }

    /// Puts instructions at the start of a page, with 0 after them.
    pub fn page(&mut self, page: usize, words: &[u16]) {
        let place = &mut self.rom[page * 0x200..][..0x200];
        place.fill(0);
        for (bytes, word) in place.as_chunks_mut().0.iter_mut().zip(words) {
            *bytes = word.to_le_bytes();
        }
    }

    pub fn write(&mut self, address: u32, value: u8) {
        self.chip.write(address, value, self.clock, &self.rom, &mut self.ram);
    }

    pub fn set_long(&mut self, address: u32, value: u32) {
        for (at, &byte) in (address..).zip(&value.to_le_bytes()[..3]) {
            self.write(at, byte);
        }
    }

    pub fn read(&mut self, address: u32) -> Option<u8> {
        self.chip.read(address, self.clock, &self.rom, &mut self.ram)
    }

    pub fn status(&mut self) -> u8 {
        self.read(0x7F5E).unwrap()
    }

    pub fn wait(&mut self, clocks: u64) {
        self.clock += clocks;
        self.chip.run_to(self.clock, &self.rom, &mut self.ram);
    }

    /// Runs up to the start of a cycle: what begins in it is not done.
    pub fn run_to_cycle(&mut self, cycle: u64) {
        while self.chip.rate.cycle(self.clock + 1) <= cycle {
            self.clock += 1;
        }
        self.chip.run_to(self.clock, &self.rom, &mut self.ram);
    }

    /// Loads a page into a half of the cache, and waits for it.
    pub fn load(&mut self, half: u8, page: u16) {
        self.write(0x7F4D, page as u8);
        self.write(0x7F4E, (page >> 8) as u8);
        self.write(0x7F48, half);
        self.finish();
    }

    pub fn start(&mut self, page: u16, at: u8) {
        self.write(0x7F4D, page as u8);
        self.write(0x7F4E, (page >> 8) as u8);
        self.write(0x7F4F, at);
    }

    /// Runs until the chip does nothing, and gives the cycles that its work took from now.
    pub fn finish(&mut self) -> u64 {
        let before = self.chip.rate.cycle(self.clock);
        for _ in 0..200_000 {
            if self.chip.is_quiet() {
                return self.chip.now - before;
            }
            self.wait(20);
        }
        panic!("it never ends: {:?}", self.chip.work);
    }

    pub fn dma(&mut self, from: u32, to: u32, length: u16) {
        self.set_long(0x7F40, from);
        self.write(0x7F43, length as u8);
        self.write(0x7F44, (length >> 8) as u8);
        self.write(0x7F45, to as u8);
        self.write(0x7F46, (to >> 8) as u8);
        self.write(0x7F47, (to >> 16) as u8);
    }
}

/// Runs instructions on a chip that is set up before, and gives it after they are done.
pub fn run(words: &[u16], set_up: impl FnOnce(&mut Rig)) -> Rig {
    let mut rig = Rig::new();
    let mut words = words.to_vec();
    words.push(STOP);
    rig.page(0, &words);
    rig.load(0, 0);
    set_up(&mut rig);
    rig.start(0, 0);
    rig.finish();
    assert_eq!(rig.chip.work, Work::Idle);
    rig
}

/// Numbers that look random and are the same each time (xorshift).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    pub fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }
}
