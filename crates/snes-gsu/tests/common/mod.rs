//! What several tests use. Not all of them use all of it.
#![allow(dead_code)]

use snes_gsu::{Gsu, Model};

/// SFR's bits.
pub const Z: u16 = 0x0002;
pub const C: u16 = 0x0004;
pub const S: u16 = 0x0008;
pub const V: u16 = 0x0010;
pub const GO: u16 = 0x0020;
pub const READS: u16 = 0x0040;
pub const IRQ: u16 = 0x8000;
pub const FLAGS: u16 = Z | C | S | V;

/// SCMR with both buses.
pub const BOTH: u8 = 0x18;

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

/// A GSU with its memory, and the main processor's time.
#[derive(Clone, Debug, PartialEq)]
pub struct Cart {
    pub gsu: Gsu,
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub now: u64,
}

impl Cart {
    /// A cartridge with 1 MB of ROM with NOPs, and 64 KB of empty RAM.
    pub fn new(model: Model) -> Self {
        Self { gsu: Gsu::new(model), rom: vec![1; 0x10_0000], ram: vec![0; 0x1_0000], now: 0 }
    }

    /// A GSU-2 whose ROM starts with a program at $00:8000, which it has the buses for.
    pub fn with(program: &[u8]) -> Self {
        let mut cart = Self::new(Model::Gsu2);
        cart.rom[..program.len()].copy_from_slice(program);
        cart.write(0x303a, BOTH);
        cart
    }

    /// A GSU-2 whose code cache the main processor has filled with a program at 0.
    pub fn cached(program: &[u8]) -> Self {
        let mut cart = Self::with(&[]);
        cart.load_cache(program);
        cart
    }

    /// Puts a program into the cache from its start on, with NOPs until the end of its last line.
    pub fn load_cache(&mut self, program: &[u8]) {
        let length = (program.len() + 1).next_multiple_of(16);
        for at in 0..length {
            let byte = program.get(at).copied().unwrap_or(1);
            self.write(0x3100 + at as u32, byte);
        }
    }

    pub fn write(&mut self, address: u32, value: u8) {
        self.gsu.write(address, value, self.now, &self.rom, &mut self.ram);
    }

    pub fn read(&mut self, address: u32) -> Option<u8> {
        self.gsu.read(address, self.now, &self.rom, &mut self.ram)
    }

    /// Reads two bytes, the lower one first.
    pub fn read_word(&mut self, address: u32) -> u16 {
        let low = self.read(address).unwrap();
        u16::from_le_bytes([low, self.read(address + 1).unwrap()])
    }

    pub fn sfr(&mut self) -> u16 {
        self.read_word(0x3030)
    }

    pub fn flags(&mut self) -> u16 {
        u16::from(self.read(0x3030).unwrap()) & FLAGS
    }

    pub fn set(&mut self, register: u32, value: u16) {
        self.write(0x3000 + register * 2, value as u8);
        self.write(0x3001 + register * 2, (value >> 8) as u8);
    }

    pub fn get(&mut self, register: u32) -> u16 {
        self.read_word(0x3000 + register * 2)
    }

    pub fn run_to(&mut self, time: u64) {
        self.now = time;
        self.gsu.run_to(time, &self.rom, &mut self.ram);
    }

    /// Runs it until it stops, and gives the time that this took. It must take less than
    /// 100,000 clocks, and the IRQ must not be off.
    pub fn finish(&mut self) -> u64 {
        let start = self.now;
        while let Some(time) = self.gsu.next_event() {
            assert!(time < start + 100_000, "it does not stop");
            self.run_to(time);
        }
        assert!(!self.gsu.running(), "it waits for a bus");
        self.now - start
    }

    /// Starts it at an address, and runs it until it stops. This gives the time it took. The
    /// interrupt of the last run is cleared first: there is no event before that.
    pub fn go(&mut self, address: u16) -> u64 {
        self.read(0x3031);
        self.set(15, address);
        self.finish()
    }

    /// How many cycles a program in the cache takes at 10.7 MHz, without the first
    /// NOP and without the STOP that has to be at its end.
    pub fn cycles(&mut self) -> u64 {
        let time = self.go(0);
        assert_eq!(time % 2, 0);
        time / 2 - 2
    }

    pub fn ram_word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.ram[at], self.ram[at + 1]])
    }
}

/// Bytes that are a program more often than random ones, as no STOP and no jump is so frequent.
pub fn random_program(random: &mut Random, length: usize) -> Vec<u8> {
    (0..length)
        .map(|_| match random.below(24) {
            0..=11 => random.byte(),
            12 => 0x4c,
            13 => [0x02, 0x3c, 0xdf, 0xef][random.below(4) as usize],
            14..=15 => 0x3d + random.below(3) as u8,
            16 => 0x30 + random.below(12) as u8,
            17 => 0x05 + random.below(11) as u8,
            18 => 0xde,
            19 => 0x4e,
            20 => 0xf0 + random.below(16) as u8,
            _ => 0x10 + random.below(0xf0) as u8,
        })
        .collect()
}
