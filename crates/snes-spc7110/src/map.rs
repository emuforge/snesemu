//! Where the ROMs, the RAM and the registers are.
//!
//! Charles MacDonald looked at all banks on a console with Tengai Makyou Zero (neviksti quotes it on
//! 2008-07-11), and Dark Force's document has the same for the ROM. Where fullsnes only says
//! "probably", this is what they say: fullsnes expects the ROM in $40-$7F too, where MacDonald found
//! nothing.

/// How large the program ROM is. It comes first in a ROM file, and the data ROM follows (fullsnes,
/// "SPC7110 Memory and I/O Map"). All three games have this size.
pub const PROGRAM: usize = 0x10_0000;

/// What an address of the main processor has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The chip's registers: $4800-$4842, but for those that do not exist.
    Registers,
    /// Bank $50, in which each address is like $4800.
    Decompressed,
    /// A byte of the program ROM. It still has to be put into its size.
    Program(usize),
    /// A byte of the data ROM. It still has to be put into its size.
    Data(usize),
    /// A byte of the cartridge's RAM, if $4830 lets it be used.
    Ram(usize),
    /// Nothing of the cartridge.
    Nothing,
}

/// What a 24-bit address has, with what $4831-$4833 have.
pub(crate) fn place(address: u32, banks: [u8; 3]) -> Place {
    let address = address as usize;
    let (bank, low) = (address >> 16 & 0xFF, address & 0xFFFF);
    let data = |window: usize| Place::Data(usize::from(banks[window]) << 20 | address & 0xF_FFFF);
    match (bank, low) {
        (0xC0..=0xCF, _) => Place::Program(address & 0xF_FFFF),
        (0xD0..=0xFF, _) => data((bank >> 4) - 0xD),
        (0x50, _) => Place::Decompressed,
        (0x40..=0x7F, _) => Place::Nothing,
        // MacDonald saw the program ROM in $00-$1F and the data ROM in $20-$3F, "(banked?)". That the
        // latter is the upper halves of $E0-$FF is a guess.
        (_, 0x8000..) if bank & 0x20 == 0 => Place::Program(address & 0xF_FFFF),
        (_, 0x8000..) => data((bank >> 4 & 3) - 1),
        (_, 0x6000..) => Place::Ram(low & 0x1FFF),
        (_, 0x4800..=0x480C | 0x4810..=0x4818 | 0x481A | 0x4820..=0x4834 | 0x4840..=0x4842) => {
            Place::Registers
        }
        _ => Place::Nothing,
    }
}

/// Puts an address into a ROM or RAM of any size, or `None` if there is none.
///
/// A size that is a power of two repeats, as all sizes in the three games are ("mirrored according to
/// rom size", Dark Force). Of any other, the largest power of two in it comes first, and the rest
/// repeats after it, up to the next power of two. That is how it is in other cartridges.
#[must_use]
pub const fn mirror(mut at: usize, mut size: usize) -> Option<usize> {
    if size == 0 {
        return None;
    }
    let mut start = 0;
    loop {
        let first = 1 << size.ilog2();
        if first == size {
            return Some(start + (at & (size - 1)));
        }
        at &= (first << 1) - 1;
        if at < first {
            return Some(start + at);
        }
        at -= first;
        start += first;
        size -= first;
    }
}

/// Where in a ROM file of a size an address of the data ROM is.
pub(crate) fn data_address(at: usize, size: usize) -> Option<usize> {
    mirror(at, size.saturating_sub(PROGRAM)).map(|at| PROGRAM + at)
}

/// Reads the data ROM of a ROM file. Without one, it is 0 (a guess).
pub(crate) fn data_byte(at: u32, rom: &[u8]) -> u8 {
    data_address(at as usize, rom.len()).map_or(0, |at| rom[at])
}
