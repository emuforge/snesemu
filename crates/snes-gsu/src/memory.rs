//! The ROM and the RAM while the GSU runs.

use crate::Gsu;
use crate::map::{Bus, bus, mirror};
use crate::timing::Pace;

/// What is told about each byte of the RAM before it is written, and about each instruction.
pub(crate) trait Log {
    /// The byte at `index` was `old`.
    fn note(&mut self, index: usize, old: u8);

    /// An instruction that began at a time was done.
    fn did(&mut self, began: u64, gsu: &Gsu);

    /// Whether there is room for what any one instruction does.
    fn has_room(&self) -> bool;
}

impl Log for () {
    #[inline]
    fn note(&mut self, _: usize, _: u8) {}

    #[inline]
    fn did(&mut self, _: u64, _: &Gsu) {}

    #[inline]
    fn has_room(&self) -> bool {
        true
    }
}

/// The memory and times for one run.
pub(crate) struct Memory<'a, L> {
    pub rom: &'a [u8],
    pub ram: &'a mut [u8],
    pub pace: Pace,
    pub log: L,
}

impl<L: Log> Memory<'_, L> {
    /// A byte from the GSU's address space.
    #[inline]
    pub fn read(&self, address: u32) -> u8 {
        match bus(address) {
            Bus::Rom(offset) => get(self.rom, offset),
            Bus::Ram(offset) => get(self.ram, offset),
            Bus::Nothing => 0,
        }
    }

    /// A byte from the RAM. Offsets have 17 bits.
    #[inline]
    pub fn read_ram(&self, offset: usize) -> u8 {
        get(self.ram, offset)
    }

    /// Writes a byte to the RAM. Offsets have 17 bits.
    #[inline]
    pub fn write_ram(&mut self, offset: usize, value: u8) {
        let index = if offset < self.ram.len() {
            offset
        } else {
            match mirror(offset, self.ram.len()) {
                Some(index) => index,
                None => return,
            }
        };
        self.log.note(index, self.ram[index]);
        self.ram[index] = value;
    }
}

/// A byte of a memory that repeats, or 0 without any memory (a guess).
#[inline]
fn get(memory: &[u8], offset: usize) -> u8 {
    match memory.get(offset) {
        Some(&value) => value,
        None => mirror(offset, memory.len()).map_or(0, |index| memory[index]),
    }
}
