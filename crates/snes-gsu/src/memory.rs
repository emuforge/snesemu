//! The ROM and the RAM while the GSU runs.

use crate::Gsu;
use crate::map::{Bus, bus, mirror};
use crate::timing::Pace;

/// What is told about each byte of the RAM before it is written, and about each instruction.
pub(crate) trait Log {
    /// Whether `did` also needs to be called when `prefix.alt` or `prefix.with` changes
    /// (for SFR high byte `$3031` tracking).
    const TRACK_PREFIX: bool = false;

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
    /// Start and length (in bytes, up to `0x200`) of a contiguous range of loaded cache lines,
    /// valid only while `Gsu::filled == 0`. `fast_len == 0` disables the fast fetch check.
    pub fast_base: u16,
    pub fast_len: u16,
}

impl<'a, L: Log> Memory<'a, L> {
    #[inline]
    pub fn new(rom: &'a [u8], ram: &'a mut [u8], pace: Pace, log: L) -> Self {
        Self { rom, ram, pace, log, fast_base: 0, fast_len: 0 }
    }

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
            match mirror_cold(offset, self.ram.len()) {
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
        None => mirror_cold(offset, memory.len()).map_or(0, |index| memory[index]),
    }
}

#[cold]
#[inline(never)]
fn mirror_cold(offset: usize, size: usize) -> Option<usize> {
    mirror(offset, size)
}
