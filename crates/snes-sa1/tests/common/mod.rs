//! A chip with its ROM and BW-RAM, and a program for it.
#![allow(dead_code, reason = "each test file uses only some of this")]

use snes_sa1::{Region, Sa1};

/// Numbers that look random, and are the same each time (xorshift).
#[derive(Clone)]
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, limit: u64) -> u64 {
        (self.next() >> 8) % limit
    }

    pub fn byte(&mut self) -> u8 {
        (self.next() >> 24) as u8
    }

    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.byte()).collect()
    }

    pub fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len() as u64) as usize]
    }
}

/// The main processor's side of everything. Each access is 8 clocks after the one before.
#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    pub chip: Sa1,
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub clock: u64,
}

impl Machine {
    /// A machine with this ROM, and 256 KB of BW-RAM. The SA-1 is still in reset.
    pub fn with_rom(rom: Vec<u8>) -> Self {
        let chip = Sa1::new(Region::Ntsc);
        Self { chip, rom, ram: vec![0; 0x4_0000], clock: 0 }
    }

    /// A machine with a program at $008000, the SA-1's NMI handler at $009000, and its IRQ
    /// handler at $00A000. The rest of the ROM is STP. Both sides can write everywhere. The
    /// SA-1 starts in native mode, with 8-bit registers and its stack at $07FF.
    pub fn new(program: &[u8], nmi: &[u8], irq: &[u8]) -> Self {
        let mut rom = vec![0xDB; 0x10_0000];
        let start = [
            0x18, 0xFB, // CLC, XCE
            0xC2, 0x10, 0xA2, 0xFF, 0x07, 0x9A, 0xE2,
            0x30, // REP #$10, LDX #$07FF, TXS, SEP #$30
            0xA9, 0xFF, 0x8D, 0x2A, 0x22, // LDA #$FF, STA $222A
            0xA9, 0x80, 0x8D, 0x27, 0x22, // LDA #$80, STA $2227
        ];
        let parts = [(0, &start[..]), (start.len(), program), (0x1000, nmi), (0x2000, irq)];
        for (at, part) in parts {
            rom[at..at + part.len()].copy_from_slice(part);
        }
        let mut machine = Self::with_rom(rom);
        machine.write_all(&[
            (0x2204, 0x80),
            (0x2206, 0x90),
            (0x2208, 0xA0),
            (0x2226, 0x80),
            (0x2229, 0xFF),
        ]);
        machine
    }

    /// Lets the SA-1 run.
    pub fn start(&mut self) {
        self.write(0x2200, 0x00);
    }

    pub fn read_open(&mut self, address: u32) -> Option<u8> {
        self.clock += 8;
        self.chip.read(address, self.clock, &self.rom, &mut self.ram)
    }

    pub fn read(&mut self, address: u32) -> u8 {
        self.read_open(address).expect("there is something at this address")
    }

    pub fn write(&mut self, address: u32, value: u8) {
        self.clock += 8;
        self.chip.write(address, value, self.clock, &self.rom, &mut self.ram);
    }

    pub fn write_all(&mut self, writes: &[(u32, u8)]) {
        for &(address, value) in writes {
            self.write(address, value);
        }
    }

    pub fn vector(&mut self, address: u32) -> Option<u8> {
        self.clock += 8;
        self.chip.vector(address, self.clock, &self.rom, &mut self.ram)
    }

    pub fn run(&mut self, clocks: u64) {
        self.clock += clocks;
        self.chip.run_to(self.clock, &self.rom, &mut self.ram);
    }

    /// Runs the SA-1's program until STP.
    pub fn run_to_stop(&mut self) {
        for _ in 0..100_000 {
            if self.chip.processor().next == snes_65816::Next::Stopped {
                return;
            }
            self.run(64);
        }
        panic!("the program does not end: {:?}", self.chip.processor());
    }

    /// Runs in steps of a clock until something is true, and gives its time.
    pub fn run_until(&mut self, mut done: impl FnMut(&Self) -> bool) -> u64 {
        for _ in 0..3_000_000 {
            if done(self) {
                return self.clock;
            }
            self.run(1);
        }
        panic!("it did not happen");
    }

    /// Runs a program that only writes these values, and then stops.
    pub fn writing(writes: &[(u16, u8)]) -> Self {
        Self::new(&store_all(writes), &[], &[])
    }
}

/// LDA and STA for each write.
pub fn store_all(writes: &[(u16, u8)]) -> Vec<u8> {
    let store = |&(address, value): &(u16, u8)| {
        let [low, high] = address.to_le_bytes();
        [0xA9, value, 0x8D, low, high]
    };
    writes.iter().flat_map(store).collect()
}

/// Copies bytes from $2300 and above to I-RAM: LDA and STA for each one.
pub fn copy_all(copies: &[(u16, u16)]) -> Vec<u8> {
    let copy = |&(from, to): &(u16, u16)| {
        let ([a, b], [c, d]) = (from.to_le_bytes(), to.to_le_bytes());
        [0xAD, a, b, 0x8D, c, d]
    };
    copies.iter().flat_map(copy).collect()
}

impl Machine {
    /// A machine whose SA-1 has nothing in ROM to run. It runs what [`Machine::run_own`] gives it.
    pub fn bare(rom: Vec<u8>, ram: Vec<u8>) -> Self {
        let mut machine = Self { ram, ..Self::with_rom(rom) };
        machine.write_all(&[(0x2203, 0x00), (0x2204, 0x31)]);
        machine
    }

    /// Resets the SA-1, and lets it run a program of up to 254 bytes from $3100 to its end. It
    /// starts in emulation mode. What this changes is put back, but not I-RAM at $3100 and the
    /// stack pointer.
    pub fn run_own(&mut self, program: &[u8]) {
        self.write_all(&[(0x2200, 0x20), (0x2229, 0xFF)]);
        for (address, &byte) in (0x3100..).zip(program.iter().chain(&[0xDB])) {
            self.write(address, byte);
        }
        self.write(0x2200, 0x00);
        self.run(8);
        self.run_to_stop();
    }

    /// The SA-1 reads a byte. This changes $3000, and lets it write to I-RAM.
    pub fn own_read(&mut self, address: u32) -> u8 {
        let [low, high, bank, _] = address.to_le_bytes();
        // LDA #$FF, STA $222A, LDA address, STA $003000
        self.run_own(&[
            0xA9, 0xFF, 0x8D, 0x2A, 0x22, 0xAF, low, high, bank, 0x8F, 0x00, 0x30, 0x00,
        ]);
        self.read(0x3000)
    }

    /// The SA-1 writes a byte.
    pub fn own_write(&mut self, address: u32, value: u8) {
        let [low, high, bank, _] = address.to_le_bytes();
        // LDA #value, STA address
        self.run_own(&[0xA9, value, 0x8F, low, high, bank]);
    }
}
