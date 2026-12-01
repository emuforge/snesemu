//! Where the ROM and the cartridge's RAM are. Near's posts of 2016-04-29 have the map, except for
//! what [`mirror`] does.

/// What an address of the main processor has. ROM and RAM still have to be put into their size with
/// [`mirror`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The chip's registers, $4800-$480F.
    Registers,
    /// A byte of the ROM.
    Rom(usize),
    /// A byte of the cartridge's RAM.
    Ram(usize),
    /// Nothing of the cartridge.
    Nothing,
}

/// What a 24-bit address has, with what $4804-$4807 have.
pub(crate) fn place(address: u32, banks: [u8; 4]) -> Place {
    let address = address as usize;
    let (bank, low) = (address >> 16 & 0xFF, address & 0xFFFF);
    match (bank, low) {
        (0xC0..=0xFF, _) => {
            Place::Rom(usize::from(banks[bank >> 4 & 3] & 0x0F) << 20 | address & 0xF_FFFF)
        }
        (0x70..=0x73, _) => Place::Ram(address & 0x3_FFFF),
        (0x40..=0x7F, _) => Place::Nothing,
        (_, 0x8000..) => {
            let halved = match bank {
                0x20..=0x3F => banks[1] & 0x80 != 0,
                0xA0..=0xBF => banks[3] & 0x80 != 0,
                _ => false,
            };
            let bank = bank & if halved { 0x1F } else { 0x3F };
            Place::Rom(bank << 15 | low & 0x7FFF)
        }
        (_, 0x6000..) => Place::Ram(low & 0x1FFF),
        (_, 0x4800..0x4810) => Place::Registers,
        _ => Place::Nothing,
    }
}

/// Puts an address into a ROM or RAM of any size, or `None` if there is none.
///
/// A size that is a power of two repeats. Of any other, the largest power of two in it comes first,
/// and the rest repeats after it, up to the next power of two. Star Ocean's ROM is 4 MB and 2 MB, so
/// blocks 6 and 7 are 4 and 5 again: AWJ expects that, and it was not measured.
#[must_use]
pub const fn mirror(mut at: usize, mut size: usize) -> Option<usize> {
    if size == 0 {
        return None;
    }
    let mut start = 0;
    loop {
        // The whole of it as chips see it, and its first one.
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
