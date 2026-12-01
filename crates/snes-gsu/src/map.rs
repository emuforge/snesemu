//! What is at which address, for the main processor and for the GSU.
//!
//! (fullsnes, "GSU-n Memory Map".) MC1 and GSU-1 have no A23, so banks $80-FF are banks $00-7F
//! again ("Pinouts GSU Chips").

use crate::Model;

/// What the main processor has at an address.
///
/// Offsets are those before the memory repeats ([`mirror`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Nothing of the chip's: open bus.
    Nothing,
    /// [`Gsu::read`](crate::Gsu::read) and [`Gsu::write`](crate::Gsu::write).
    Registers,
    /// The ROM, or [`vector`] while the GSU has it.
    Rom(usize),
    /// The RAM. The main processor cannot use it while the GSU has it.
    Ram(usize),
}

impl Model {
    /// What the main processor has at a 24-bit address.
    ///
    /// Everything that this says depends only on an address's upper 16 bits, except
    /// for the end of MC1's registers at $3480. [`Gsu::read`](crate::Gsu::read) says `None`
    /// there too, so it can be used for pages of 256 bytes.
    ///
    /// On the GSU-2, banks $80-BF (upper halves) and $C0-FF are for a second ROM that only the main
    /// processor can use, and $78-79 for backup RAM. No known cartridge has them, so
    /// they are open bus. **GSU-1's window at $78 is unknown,** and it is treated the same.
    pub const fn place(self, address: u32) -> Place {
        let bank = (address >> 16) as usize & 0xff;
        let low = address as usize & 0xffff;
        let half = bank & 0x7f;
        let full = (half & 0x1f) << 16 | low;
        if half < 0x40 {
            return match low {
                0x3000..0x3480 => Place::Registers,
                0x3480..0x3500 if !matches!(self, Self::Mario) => Place::Registers,
                0x6000..0x8000 if !matches!(self, Self::Mario) => Place::Ram(low & 0x1fff),
                0x8000.. => match self {
                    Self::Mario if half >= 0x20 => Place::Nothing,
                    Self::Gsu2 if bank >= 0x80 => Place::Nothing,
                    _ => Place::Rom(half << 15 | low & 0x7fff),
                },
                _ => Place::Nothing,
            };
        }
        match (self, half) {
            // $7E and $7F are the console's own RAM.
            (Self::Mario, 0x60..=0x7d) => Place::Ram(low),
            // $E0-FF is all MC1's, as the console's RAM is only in $7E and $7F.
            (Self::Mario, 0x7e | 0x7f) if bank >= 0x80 => Place::Ram(low),
            (Self::Gsu1, 0x40..=0x5f) => Place::Rom(full),
            (Self::Gsu1, 0x70 | 0x71) => Place::Ram((half & 1) << 16 | low),
            (Self::Gsu2, 0x40..=0x5f) if bank < 0x80 => Place::Rom(full),
            (Self::Gsu2, 0x70 | 0x71) if bank < 0x80 => Place::Ram((half & 1) << 16 | low),
            _ => Place::Nothing,
        }
    }
}

/// What the main processor reads at any ROM address while the GSU has the ROM.
///
/// These are the vectors that it needs for interrupts: $0108 for NMI and $010C for IRQ, for
/// example. (fullsnes, "GSU-n Memory Map", "GSU Interrupt Vectors".)
pub const fn vector(address: u32) -> u8 {
    match address & 0xf {
        0x4 => 0x04,
        0xa => 0x08,
        0xe => 0x0c,
        even if even & 1 == 0 => 0x00,
        _ => 0x01,
    }
}

/// Where an offset is in a memory with `size` bytes that repeats, if it has any.
///
/// A size that is a power of two repeats as it is. Otherwise, the largest power of two
/// comes first, and then the rest, which repeats in the same way until the next power of
/// two. For ROMs, that is the SNESdev Wiki's "ROM header". **For RAM, it is a guess,** and
/// no known cartridge has such a size.
pub const fn mirror(mut offset: usize, mut size: usize) -> Option<usize> {
    if size == 0 {
        return None;
    }
    let mut start = 0;
    loop {
        offset %= match size.checked_next_power_of_two() {
            Some(whole) => whole,
            None => return None,
        };
        if offset < size {
            return Some(start + offset);
        }
        // This is only reached when the size is no power of two.
        let first = 1 << size.ilog2();
        start += first;
        offset -= first;
        size -= first;
    }
}

/// What the GSU has at one of its addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bus {
    Rom(usize),
    Ram(usize),
    /// **A guess:** the rest reads as 0. That is STOP when it is run.
    Nothing,
}

/// What the GSU has at a 24-bit address.
///
/// fullsnes only has the GSU-2's. **A guess:** the others have the same. MC1's and GSU-1's
/// ROMs have up to 1 MB, so it repeats there.
#[inline]
pub(crate) const fn bus(address: u32) -> Bus {
    let low = address as usize & 0xffff;
    match (address >> 16) as u8 {
        bank @ 0x00..=0x3f => Bus::Rom((bank as usize) << 15 | low & 0x7fff),
        bank @ 0x40..=0x5f => Bus::Rom((bank as usize & 0x1f) << 16 | low),
        bank @ 0x70..=0x71 => Bus::Ram((bank as usize & 1) << 16 | low),
        _ => Bus::Nothing,
    }
}
