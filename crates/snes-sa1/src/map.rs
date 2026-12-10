//! Where things are: the ROM's blocks, BW-RAM with its windows and bitmap, and what may be
//! written. From fullsnes, "Cart SA-1" and "SA-1 Memory Control", and the Super Famicom
//! Development Wiki's "SA-1 Registers" ("the wiki" here).

use forge_state::state_struct;

/// BW-RAM has 256 KB of addresses, from $400000 on.
const BW_RAM: u32 = 0x4_0000;

/// What an address has, for both processors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Area {
    /// The lower half of banks $00-3F and $80-BF.
    Low(u16),
    Rom,
    /// Banks $40-4F.
    BwRam,
    /// Banks $60-6F, which only the SA-1 has.
    Bitmap,
    Nothing,
}

/// What the lower half of banks $00-3F and $80-BF has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Low {
    /// $0000-07FF, which is I-RAM for the SA-1 only.
    OwnIRam,
    /// $3000-37FF.
    IRam,
    /// $2200-23FF.
    Register,
    /// $6000-7FFF, 8 KB of BW-RAM.
    Window,
    Nothing,
}

/// Finds the area of a 24-bit address.
#[inline(always)]
pub(crate) fn area(address: u32) -> Area {
    match address >> 22 & 3 {
        3 => Area::Rom,
        0 | 2 if address & 0x8000 != 0 => Area::Rom,
        0 | 2 => Area::Low(address as u16),
        _ => match address >> 20 & 3 {
            0 => Area::BwRam,
            2 => Area::Bitmap,
            _ => Area::Nothing,
        },
    }
}

/// Finds what a lower half has.
#[inline(always)]
pub(crate) fn low(address: u16) -> Low {
    match address >> 11 {
        0 => Low::OwnIRam,
        6 => Low::IRam,
        4 if matches!(address, 0x2200..=0x23FF) => Low::Register,
        12..=15 => Low::Window,
        _ => Low::Nothing,
    }
}

/// Where a dot of the bitmap is: the byte, and its bits there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dot {
    pub byte: u32,
    pub shift: u32,
    pub mask: u8,
}

/// The registers $2220 to $222A and $223F.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Map {
    /// CXB, DXB, EXB and FXB.
    pub blocks: [u8; 4],
    /// BMAPS and BMAP: which 8 KB are at $6000-7FFF.
    pub main_window: u8,
    pub window: u8,
    /// SBWE and CBWE, BWPA, and SIWP and CIWP.
    pub main_writes_bw_ram: u8,
    pub writes_bw_ram: u8,
    pub protected: u8,
    pub main_writes_i_ram: u8,
    pub writes_i_ram: u8,
    /// BBF.
    pub format: u8,
    /// Direct-mapped cache of 4 KB ROM pages, for finding bytes quickly. Follows from `blocks`.
    pub page: PageCache,
}
// `page` is found again: [`PageCache::NONE`].
state_struct!(Map {
    blocks,
    main_window,
    window,
    main_writes_bw_ram,
    writes_bw_ram,
    protected,
    main_writes_i_ram,
    writes_i_ram,
    format,
} skip { page });

/// A cached 4 KB page of the ROM.
#[derive(Clone, Copy, Debug)]
struct Page {
    number: u32,
    start: u32,
}

impl Page {
    const NONE: Self = Self { number: u32::MAX, start: 0 };
    const SIZE: u32 = 0x1000;
}

/// A 16-entry direct-mapped cache of 4 KB ROM pages. It is no part of a state or comparison.
/// **Writing a block has to forget it.** It stays right as long as the ROM is the same one in all calls.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageCache([Page; 16]);

impl PartialEq for PageCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for PageCache {}

impl PageCache {
    pub(crate) const NONE: Self = Self([Page::NONE; 16]);

    #[cfg(test)]
    #[inline(always)]
    pub(crate) fn has(&self, address: u32) -> bool {
        let num = address >> 12;
        self.0[num as usize & 0xF].number == num
    }
}

impl Map {
    /// Reads a byte of the ROM, at an address that has it.
    #[inline(always)]
    pub(crate) fn read_rom(&mut self, address: u32, rom: &[u8]) -> u8 {
        let num = address >> 12;
        let page = self.page.0[num as usize & 0xF];
        if page.number == num
            && let Some(&value) = rom.get((page.start | (address & 0xFFF)) as usize)
        {
            return value;
        }
        self.read_new_page(address, rom)
    }

    /// Reads two bytes of the ROM in the same 4 KB page, if cached.
    #[inline(always)]
    pub(crate) fn read_rom_word(&self, address: u32, rom: &[u8]) -> Option<u16> {
        let num = address >> 12;
        let page = self.page.0[num as usize & 0xF];
        if page.number == num {
            let at = (page.start | (address & 0xFFF)) as usize;
            if let Some(bytes) = rom.get(at..at + 2) {
                return Some(u16::from_le_bytes([bytes[0], bytes[1]]));
            }
        }
        None
    }

    #[inline(never)]
    fn read_new_page(&mut self, address: u32, rom: &[u8]) -> u8 {
        let start = self.rom(address & !0xFFF);
        // All of the page is there, and is not a part that repeats.
        if (start + Page::SIZE) as usize <= rom.len() {
            let num = address >> 12;
            self.page.0[num as usize & 0xF] = Page { number: num, start };
        }
        rom_byte(rom, self.rom(address))
    }

    /// After a reset (fullsnes, "SA-1 I/O Map").
    pub(crate) const RESET: Self = Self {
        blocks: [0, 1, 2, 3],
        main_window: 0,
        window: 0,
        main_writes_bw_ram: 0,
        writes_bw_ram: 0,
        protected: 0xFF,
        main_writes_i_ram: 0,
        writes_i_ram: 0,
        format: 0,
        page: PageCache::NONE,
    };

    /// Where an address is in the ROM's 8 MB, for both processors. Banks $C0-FF have four blocks of
    /// 1 MB as HiROM. The upper halves of banks $00-3F and $80-BF have four as LoROM: the same ones
    /// where bit 7 of the register is set, and otherwise the first 4 MB of the ROM.
    ///
    /// It gives every address a place, as DMA needs. Only those in [`Area::Rom`] are ROM for a
    /// processor.
    ///
    /// The wiki's formulas for LoROM (`addr & $0F7FFF` and others) leave out 32 KB in every
    /// 64. Its author calls them not researched enough. fullsnes says that each block is
    /// 1 MB, and that banks $00 and $01 are the same as one HiROM bank, so this is that.
    #[inline(always)]
    pub(crate) fn rom(&self, address: u32) -> u32 {
        if address & 0x40_0000 != 0 {
            let block = self.blocks[(address >> 20 & 3) as usize];
            u32::from(block & 7) << 20 | address & 0xF_FFFF
        } else {
            let slot = address >> 21 & 1 | address >> 22 & 2;
            let block = self.blocks[slot as usize];
            let block = if block & 0x80 != 0 { u32::from(block & 7) } else { slot };
            block << 20 | address >> 1 & 0xF_8000 | address & 0x7FFF
        }
    }

    /// Where an address of the main processor's window is in BW-RAM.
    #[inline]
    pub(crate) fn main_window(&self, address: u16) -> u32 {
        u32::from(self.main_window & 0x1F) << 13 | u32::from(address & 0x1FFF)
    }

    /// Where an address of the SA-1's window is in BW-RAM, or, if its second value is true, in
    /// the bitmap.
    #[inline]
    pub(crate) fn window(&self, address: u16) -> (u32, bool) {
        let bitmap = self.window & 0x80 != 0;
        let blocks = if bitmap { 0x7F } else { 0x1F };
        (u32::from(self.window & blocks) << 13 | u32::from(address & 0x1FFF), bitmap)
    }

    /// Where a dot is. Those with the lowest bits are the leftmost (fullsnes). The 1 MB of the
    /// bitmap's addresses is as large as BW-RAM with 2 bits for each dot. With 4, they repeat.
    #[inline]
    pub(crate) fn dot(&self, address: u32) -> Dot {
        let address = address & 0xF_FFFF;
        if self.format & 0x80 != 0 {
            Dot { byte: address >> 2, shift: (address & 3) * 2, mask: 0x03 }
        } else {
            Dot { byte: (address >> 1) % BW_RAM, shift: (address & 1) * 4, mask: 0x0F }
        }
    }

    /// Whether a processor can write to BW-RAM. It is the same for both.
    ///
    /// The first `256 << BWPA` bytes are protected **while SBWE and CBWE are both off.** fullsnes
    /// only says "probably" to a part of this. If each register is only for its own processor,
    /// Kirby's Dream Land 3 stays white, without sound. With this rule, its two releases go on as
    /// they do without any protection, and no other of 50 files gave another number of pictures.
    ///
    /// That the address before repeats counts is a guess, as the chip does not know how
    /// large the RAM is. The wiki's size for BWPA does not fit its own example. The example is the
    /// same as fullsnes' size.
    #[inline]
    pub(crate) fn can_write_bw_ram(&self, at: u32) -> bool {
        (self.writes_bw_ram | self.main_writes_bw_ram) & 0x80 != 0
            || at % BW_RAM >= 0x100 << (self.protected & 0x0F)
    }
}

/// Whether a write to I-RAM is allowed, for one processor's SIWP or CIWP. Each bit is for 256
/// bytes, and **sources differ** on what it means. In fullsnes, 1 allows writes, which is what this
/// does. In the wiki, 1 protects, but most games with an SA-1 stop early with that. Both say that all bits are 0 after a reset.
#[inline]
pub(crate) fn can_write_i_ram(enabled: u8, at: u32) -> bool {
    enabled >> (at >> 8 & 7) & 1 != 0
}

/// Where an address is in a RAM of any size, which repeats.
#[inline(always)]
pub(crate) fn in_ram(at: u32, size: usize) -> Option<usize> {
    let at = (at % BW_RAM) as usize;
    if at < size { Some(at) } else { at.checked_rem(size) }
}

/// Where an address is in a ROM of any size. The larger part is first, and the rest repeats until
/// it is as large (SNESdev Wiki, "ROM header"). That page fills up a rest that is no power of two.
/// Here it repeats in the same way, as in the core. Both are only conventions.
#[inline(always)]
pub(crate) fn in_rom(at: u32, size: usize) -> Option<usize> {
    let at = at as usize;
    if at < size { Some(at) } else { repeated(at, size) }
}

#[cold]
fn repeated(mut at: usize, mut size: usize) -> Option<usize> {
    let mut start = 0;
    while size != 0 {
        at %= size.next_power_of_two();
        if at < size {
            return Some(start + at);
        }
        // Here the size is no power of two, so this is smaller than it.
        let first = size.next_power_of_two() / 2;
        (start, at, size) = (start + first, at - first, size - first);
    }
    None
}

/// Reads a byte of a ROM of any size. One without any bytes gives 0.
#[inline(always)]
pub(crate) fn rom_byte(rom: &[u8], at: u32) -> u8 {
    in_rom(at, rom.len()).and_then(|at| rom.get(at)).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rom_of_any_size_repeats_its_smaller_part() {
        assert_eq!(in_rom(5, 0), None);
        assert_eq!(in_rom(0x7F_FFFF, 1), Some(0));
        // 2 + 1 is 2 + 1 + 1.
        assert_eq!(in_rom(3, 3), Some(2));
        assert_eq!(in_rom(7, 3), Some(2));
        // 4 + 2 + 1 is 4 + 2 + 1 + 1.
        assert_eq!(in_rom(7, 7), Some(6));
        // 4 + 1 is 4 + 1 + 1 + 1 + 1.
        assert_eq!([5, 6, 7, 12].map(|at| in_rom(at, 5)), [Some(4); 4]);
        for size in 1..200 {
            for at in 0..600 {
                assert!(in_rom(at, size).is_some_and(|at| at < size));
            }
        }
    }

    #[test]
    fn a_ram_of_any_size_repeats() {
        assert_eq!(in_ram(5, 0), None);
        assert_eq!(in_ram(0x4_0003, 0x2000), Some(3));
        assert_eq!(in_ram(1000, 999), Some(1));
        assert_eq!(in_ram(0x3_FFFF, 0x4_0000), Some(0x3_FFFF));
    }
}
