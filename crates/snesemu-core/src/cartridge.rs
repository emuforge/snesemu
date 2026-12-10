//! Cartridges: what the header says, and what is where for the main processor.
//!
//! The documents are the SNESdev Wiki's "ROM header" (<https://snes.nesdev.org/wiki/ROM_header>),
//! "ROM file formats" and "Memory map", and fullsnes (<https://problemkaputt.de/fullsnes.htm>),
//! "SNES Cartridge ROM Header", "Cart LoROM Mapping" and "Cart HiROM Mapping".
//!
//! **No game is recognised.** The map is chosen by what a ROM says of itself. Both documents list
//! signs of a real header, and how much each one counts here is our own choice ([`score`]).
//!
//! The header does not say which board it is, and boards differ. These are guesses:
//!
//! - **Where save memory is.** LoROM: the lower halves of banks $70-7D and $F0-FF. Older boards
//!   have it in the upper halves too. HiROM: $6000-7FFF of $20-3F and $A0-BF, where most have
//!   it. ExHiROM: the same of $80-BF. It repeats until its place is full.
//! - **Lower halves of banks $40-7D and $C0-FF, in LoROM,** repeat the upper ones.
//! - **A ROM whose size is three parts or more,** such as 4 + 2 + 1: each rest repeats in the same
//!   way. The documents say that it is padded first, and differ on how.
//!
//! - **A slot for a data pack** is always empty. fullsnes has the map of such cartridges with 3 MB
//!   ([`Map::SlotLoRom`]).
//!
//! [`chip`] finds the chip, and `chip.rs` joins it. Those that are not there are refused. ExLoROM is
//! not there either, as the documents have no map for it.

use std::fmt;

use forge_state::state_enum;

use crate::nec::Nec;

/// The bits of an address in a page.
pub(crate) const PAGE_BITS: u32 = 13;
pub(crate) const PAGES: usize = 1 << (24 - PAGE_BITS);
/// The size of a copier's header.
const COPIER: usize = 512;
/// The largest ROM that the maps reach.
const LARGEST: usize = 0x80_0000;

/// Why a file cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// It is too small or too large to be a cartridge.
    Size(usize),
    /// Nothing in it looks like a header.
    NoHeader,
    /// It has a chip that is not there yet.
    Chip(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size(size) => write!(f, "a cartridge cannot have {size} bytes"),
            Self::NoHeader => f.write_str("this does not look like a game for this console"),
            Self::Chip(chip) => {
                write!(f, "this cartridge has a chip that is not there yet: {chip}")
            }
        }
    }
}

impl std::error::Error for Error {}

/// A chip that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    /// The Cx4, a processor for mathematics.
    Cx4,
    /// The Super FX, a processor that draws.
    SuperFx,
    /// The SA-1, a second 65C816.
    Sa1,
    /// A chip of NEC's kind. Most of them are only there with [another crate](crate::nec).
    Nec(Nec),
    /// The OBC1, which helps with sprites.
    Obc1,
    /// The S-RTC, a clock.
    Srtc,
    /// The S-DD1, which decompresses data in a DMA.
    Sdd1,
    /// The SPC7110, which decompresses data.
    Spc7110 {
        /// Whether there is an RTC-4513 beside it.
        clock: bool,
    },
}

/// How a cartridge is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map {
    /// 32 KB of ROM in the upper half of each bank.
    LoRom,
    /// 64 KB of ROM in each bank.
    HiRom,
    /// As HiROM, with more than 4 MB.
    ExHiRom,
    /// LoROM with 3 MB and a slot for a data pack, which takes the place of a part of the ROM.
    /// The slot is empty here.
    SlotLoRom,
}
state_enum!(Map { LoRom, HiRom, ExHiRom, SlotLoRom });

impl Map {
    /// The ones that a header can be for. What has a slot is found after that.
    const ALL: [Self; 3] = [Self::LoRom, Self::HiRom, Self::ExHiRom];

    /// Where the header is in the file.
    const fn header(self) -> usize {
        match self {
            Self::LoRom | Self::SlotLoRom => 0x7FC0,
            Self::HiRom => 0xFFC0,
            Self::ExHiRom => 0x40_FFC0,
        }
    }

    /// The low digits of the map mode that a header there can have.
    const fn modes(self) -> &'static [u8] {
        match self {
            Self::LoRom | Self::SlotLoRom => &[0x0, 0x2, 0x3],
            Self::HiRom => &[0x1, 0xA],
            Self::ExHiRom => &[0x5],
        }
    }

    /// Where an address is in the ROM, before repeats, if it has one.
    fn rom(self, address: u32) -> Option<usize> {
        let (bank, low) = ((address >> 16) as usize, (address & 0xFFFF) as usize);
        let upper = low >= 0x8000;
        let full = bank & 0x7F >= 0x40;
        if !(upper || full) || matches!(bank, 0x7E | 0x7F) {
            return None;
        }
        Some(match self {
            Self::LoRom => (bank & 0x7F) << 15 | low & 0x7FFF,
            // fullsnes, "LoROM/SpecialLoROM Mapping Notes".
            Self::SlotLoRom => match bank {
                0x00..=0x3F | 0xA0..=0xBF => (bank & 0x3F) << 15 | low & 0x7FFF,
                0x80..=0x9F => (bank - 0x40) << 15 | low & 0x7FFF,
                _ => return None,
            },
            Self::HiRom => (bank & 0x3F) << 16 | low,
            // The ROM's highest address line is the opposite of the console's.
            Self::ExHiRom => (!bank & 0x80) << 15 | (bank & 0x3F) << 16 | low,
        })
    }

    /// Where an address is in the save memory, before repeats, if it has one.
    fn ram(self, address: u32) -> Option<usize> {
        let (bank, low) = ((address >> 16) as usize, (address & 0xFFFF) as usize);
        let small = (0x6000..0x8000).contains(&low);
        match self {
            Self::LoRom | Self::SlotLoRom => {
                (bank & 0x7F >= 0x70 && !matches!(bank, 0x7E | 0x7F) && low < 0x8000)
                    .then_some((bank & 0x0F) << 15 | low)
            }
            Self::HiRom => (small && (0x20..0x40).contains(&(bank & 0x7F)))
                .then_some((bank & 0x1F) << 13 | low & 0x1FFF),
            Self::ExHiRom => (small && (0x80..0xC0).contains(&bank))
                .then_some((bank & 0x3F) << 13 | low & 0x1FFF),
        }
    }
}

/// How fast a console's picture is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Video {
    /// About 60 pictures a second.
    #[default]
    Ntsc,
    /// About 50 pictures a second.
    Pal,
}
state_enum!(Video { Ntsc, Pal });

/// What a page of the main processor's addresses has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Nothing,
    /// The ROM from here on.
    Rom(u32),
    /// The save memory from here on.
    Ram(u32),
}

/// A cartridge. What can change is only its save memory.
#[derive(Clone, Debug)]
pub struct Cartridge {
    rom: Vec<u8>,
    ram: Vec<u8>,
    battery: bool,
    map: Map,
    chip: Option<ChipKind>,
    video: Video,
    title: String,
    pages: Box<[Page]>,
}

impl Cartridge {
    /// Reads a game's file, with or without a copier's header.
    ///
    /// # Errors
    /// It is no game, or it has a chip that is not there yet.
    pub fn load(file: &[u8]) -> Result<Self, Error> {
        let rom = without_copier(file);
        if !(0x8000..=LARGEST).contains(&rom.len()) {
            return Err(Error::Size(rom.len()));
        }
        let (_, map) = Map::ALL
            .into_iter()
            .filter_map(|map| Some((score(rom, map)?, map)))
            // The first one wins when two are as likely.
            .rev()
            .max_by_key(|&(score, _)| score)
            .filter(|&(score, _)| score > 0)
            .ok_or(Error::NoHeader)?;
        let header = &rom[map.header()..][..0x40];
        let map = if map == Map::LoRom && rom.len() == 0x30_0000 && has_slot(rom) {
            Map::SlotLoRom
        } else {
            map
        };
        let chip = match chip(rom, map) {
            None => None,
            Some("OBC1") => Some(ChipKind::Obc1),
            Some("S-RTC") => Some(ChipKind::Srtc),
            Some("Cx4") => Some(ChipKind::Cx4),
            Some("Super FX") => Some(ChipKind::SuperFx),
            Some("SA-1") => Some(ChipKind::Sa1),
            Some("DSP") => Some(ChipKind::Nec(dsp(header, map, rom.len())?)),
            // In fullsnes' table of boards, the ST010 has 1 MB of ROM, and the ST011 has 512 KB.
            Some("ST010 or ST011") if rom.len() > 0x8_0000 => Some(ChipKind::Nec(Nec::St010)),
            Some("ST010 or ST011") => return Err(Error::Chip("ST011")),
            Some("S-DD1") => Some(ChipKind::Sdd1),
            Some("SPC7110") => Some(ChipKind::Spc7110 { clock: header[0x16] == 0xF9 }),
            Some(chip) => return Err(Error::Chip(chip)),
        };
        let ram_size = match header[0x18] {
            _ if chip == Some(ChipKind::SuperFx) => super_fx_ram(rom, map),
            // It can use 256 KB.
            8 if chip == Some(ChipKind::Sa1) => 0x4_0000,
            // More than 128 KB is not a size that cartridges have.
            size @ 1..=7 if header[0x16] & 0x0F != 0 => 0x400 << size,
            _ => 0,
        };
        let title = header[..21].iter().map(|&byte| match byte {
            b' '..=b'~' => char::from(byte),
            _ => '?',
        });
        let mut cartridge = Self {
            title: title.collect::<String>().trim_end().to_owned(),
            video: video(header[0x19]),
            battery: ram_size != 0 && matches!(header[0x16] & 0x0F, 2 | 5 | 6 | 9 | 0xA),
            rom: rom.to_vec(),
            ram: vec![0xFF; ram_size],
            map,
            chip,
            pages: vec![Page::Nothing; PAGES].into(),
        };
        cartridge.map_pages();
        Ok(cartridge)
    }

    fn map_pages(&mut self) {
        for (page, what) in self.pages.iter_mut().enumerate() {
            let address = (page << PAGE_BITS) as u32;
            // An OBC1 has the RAM in another place, and gives it itself. fullsnes has the ROM
            // here, with a question mark.
            let has_ram = !self.ram.is_empty() && self.chip != Some(ChipKind::Obc1);
            let ram = self.map.ram(address).filter(|_| has_ram);
            *what = if let Some(at) = ram {
                Page::Ram((at % self.ram.len()) as u32)
            } else if let Some(at) = self.map.rom(address) {
                Page::Rom(repeated(at, self.rom.len()) as u32)
            } else {
                Page::Nothing
            };
        }
    }

    /// Reads a byte, if the cartridge has something at an address of 24 bits.
    #[inline]
    #[must_use]
    pub fn read(&self, address: u32) -> Option<u8> {
        let offset = address as usize & ((1 << PAGE_BITS) - 1);
        match self.pages[(address >> PAGE_BITS) as usize % PAGES] {
            // A ROM whose size is no multiple of a page has nothing at the end of the last one.
            Page::Rom(start) => self.rom.get(start as usize + offset).copied(),
            Page::Ram(start) => Some(self.ram[(start as usize + offset) % self.ram.len()]),
            Page::Nothing => None,
        }
    }

    /// Writes a byte, which only the save memory takes.
    #[inline]
    pub fn write(&mut self, address: u32, value: u8) {
        let offset = address as usize & ((1 << PAGE_BITS) - 1);
        if let Page::Ram(start) = self.pages[(address >> PAGE_BITS) as usize % PAGES] {
            let size = self.ram.len();
            self.ram[(start as usize + offset) % size] = value;
        }
    }

    /// What is in the page of an address. The bus has its own table of these.
    pub(crate) fn page(&self, address: u32) -> Page {
        self.pages[(address >> PAGE_BITS) as usize % PAGES]
    }

    /// A byte of the ROM, if it has that many.
    #[inline(always)]
    pub(crate) fn rom(&self, at: u32) -> Option<u8> {
        self.rom.get(at as usize).copied()
    }

    /// A byte of the ROM in a full mapped 8 KB page (guaranteed in-bounds).
    #[inline(always)]
    pub(crate) fn rom_byte(&self, at: u32) -> u8 {
        self.rom[at as usize]
    }

    /// Two bytes of the ROM in a full mapped 8 KB page (guaranteed in-bounds when `offset < OFFSET`).
    #[inline(always)]
    pub(crate) fn rom_word_fast(&self, at: u32) -> [u8; 2] {
        let i = at as usize;
        [self.rom[i], self.rom[i + 1]]
    }

    /// Two bytes of the ROM.
    #[inline(always)]
    pub(crate) fn rom_word(&self, at: u32) -> Option<[u8; 2]> {
        self.rom.get(at as usize..)?.first_chunk().copied()
    }

    /// A byte of the save memory, which repeats.
    #[inline(always)]
    pub(crate) fn ram(&self, at: u32) -> u8 {
        self.ram[at as usize & (self.ram.len() - 1)]
    }

    /// Changes one.
    #[inline(always)]
    pub(crate) fn set_ram(&mut self, at: u32, value: u8) {
        let last = self.ram.len() - 1;
        self.ram[at as usize & last] = value;
    }

    /// The ROM and the save memory, for a chip that uses them.
    pub(crate) fn memories(&mut self) -> (&[u8], &mut [u8]) {
        (&self.rom, &mut self.ram)
    }

    /// How large the ROM is.
    pub(crate) fn rom_size(&self) -> usize {
        self.rom.len()
    }

    /// Puts another ROM of the same game here, or none for a while, and gives the one that was here.
    pub(crate) fn replace_rom(&mut self, rom: Vec<u8>) -> Vec<u8> {
        std::mem::replace(&mut self.rom, rom)
    }

    /// How large the save memory is, with or without a battery.
    pub(crate) fn ram_size(&self) -> usize {
        self.ram.len()
    }

    /// The save memory, with or without a battery. It is all that can change.
    pub(crate) fn ram_mut(&mut self) -> &mut [u8] {
        &mut self.ram
    }

    /// Its chip, if it has one.
    #[must_use]
    pub fn chip(&self) -> Option<ChipKind> {
        self.chip
    }

    /// How it is connected.
    #[must_use]
    pub fn map(&self) -> Map {
        self.map
    }

    /// Which console its country code is for.
    #[must_use]
    pub fn video(&self) -> Video {
        self.video
    }

    /// The header's title. Letters that are not ASCII are question marks.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The memory that a battery keeps, if there is one.
    #[must_use]
    pub fn battery(&self) -> Option<&[u8]> {
        self.battery.then_some(&*self.ram)
    }

    /// Puts that memory back, and says whether it fits.
    pub fn load_battery(&mut self, kept: &[u8]) -> bool {
        let fits = self.battery && kept.len() == self.ram.len();
        if fits {
            self.ram.copy_from_slice(kept);
        }
        fits
    }
}

/// A file without a copier's header: 512 more bytes than a multiple of 1 KB.
#[must_use]
pub fn without_copier(file: &[u8]) -> &[u8] {
    if file.len() % 1024 == COPIER { &file[COPIER..] } else { file }
}

/// Where an address is in a ROM whose size may be no power of two. The larger part is first, and the
/// rest repeats until it is as large ("ROM header").
fn repeated(mut at: usize, mut size: usize) -> usize {
    let mut start = 0;
    loop {
        let whole = size.next_power_of_two();
        at %= whole;
        if whole == size || at < whole / 2 {
            return start + at;
        }
        start += whole / 2;
        at -= whole / 2;
        size -= whole / 2;
    }
}

/// The sum of all bytes, with repeats, and with the checksum's own four as $FF, $FF, 0 and 0.
fn checksum(rom: &[u8], header: usize) -> u16 {
    let whole = rom.len().next_power_of_two();
    let mut sum = 0u32;
    // Each part repeats as often as it fits in what is left for it.
    let (mut part, mut left, mut times) = (rom, whole, 1u32);
    while !part.is_empty() {
        let size = if part.len() == left { left } else { left / 2 };
        let (first, rest) = part.split_at(size.min(part.len()));
        let bytes = first.iter().fold(0u32, |sum, &byte| sum.wrapping_add(byte.into()));
        sum = sum.wrapping_add(bytes.wrapping_mul(times));
        if !rest.is_empty() {
            let room = rest.len().next_power_of_two();
            times = times.wrapping_mul((size / room) as u32);
            left = room;
        }
        part = rest;
    }
    // They are in the first part, or, for ExHiROM, where the second one can be.
    let own: u32 = rom[header + 0x1C..header + 0x20].iter().map(|&byte| u32::from(byte)).sum();
    let repeats = (0..whole)
        .step_by(0x8000)
        .filter(|&at| repeated(at, rom.len()) == header & !0x7FFF)
        .count() as u32;
    sum.wrapping_sub(own.wrapping_mul(repeats)).wrapping_add(0x1FE * repeats) as u16
}

/// How much a place looks like this map's header, or nothing when it is outside of the ROM. The
/// signs are in the documents, and the weights are ours. A real header needs more than 0.
fn score(rom: &[u8], map: Map) -> Option<i32> {
    let at = map.header();
    let header = rom.get(at..at + 0x40)?;
    let word = |offset: usize| u16::from_le_bytes([header[offset], header[offset + 1]]);
    let (complement, sum, reset) = (word(0x1C), word(0x1E), word(0x3C));
    // The processor starts in bank 0, where only the upper half is ROM.
    if reset < 0x8000 {
        return Some(-1);
    }
    let mut score = 0;
    if complement ^ sum == 0xFFFF {
        score += 4;
        if sum == checksum(rom, at) {
            score += 8;
        }
    }
    let mode = header[0x15];
    score += if mode & 0xE0 == 0x20 && map.modes().contains(&(mode & 0x0F)) { 4 } else { -2 };
    // It is rounded up, so it is not smaller than the ROM.
    score += i32::from((8..=13).contains(&header[0x17]) && 0x400 << header[0x17] >= rom.len());
    score += i32::from(header[0x18] <= 7);
    score += i32::from(header[0x19] <= 0x14);
    score += i32::from(header[..21].iter().all(|&byte| matches!(byte, 0x20..=0x7E | 0xA1..=0xDF)));
    let first = map.rom(reset.into()).map(|at| rom[repeated(at, rom.len())]);
    score += match first {
        // SEI, CLC, SEC, STZ, JMP and JML.
        Some(0x78 | 0x18 | 0x38 | 0x9C | 0x4C | 0x5C) => 3,
        // BRK, COP, STP, WDM and $FF.
        Some(0x00 | 0x02 | 0xDB | 0x42 | 0xFF) => -6,
        _ => 0,
    };
    // Without any of the stronger signs, it is chance.
    Some(score - 4)
}

/// Whether a LoROM cartridge has a slot for a data pack (fullsnes, "Cartridge Header of cartridges with
/// Data Pack Slot"): its game code has four letters, and Z is the first one.
fn has_slot(rom: &[u8]) -> bool {
    rom[0x7FDA] == 0x33 && rom[0x7FB2] == b'Z' && rom[0x7FB5] != b' '
}

/// The chip in a cartridge, if there is one. **Only the kind of cartridge says so.** The map mode has
/// values for some chips too, but a few games without a chip have those, with other odd bits.
fn chip(rom: &[u8], map: Map) -> Option<&'static str> {
    let at = map.header();
    let kind = rom[at + 0x16];
    if kind & 0x0F < 3 {
        return None;
    }
    Some(match kind >> 4 {
        0x0 => "DSP",
        0x1 => "Super FX",
        0x2 => "OBC1",
        0x3 => "SA-1",
        0x4 => "S-DD1",
        0x5 => "S-RTC",
        0xF => match rom[at - 1] {
            0x00 => "SPC7110",
            0x01 => "ST010 or ST011",
            0x02 => "ST018",
            0x10 => "Cx4",
            _ => "an unknown one",
        },
        _ => "an unknown one",
    })
}

/// Which DSP it is. The header only says that there is one. **fullsnes' table of boards** has the
/// DSP-2 on a LoROM board with 1 MB and 32 KB of RAM, and the DSP-3 on one with 8 KB.
///
/// The DSP-4 is on the same board as a DSP-1, without RAM. **Telling them apart is a guess:** the games with a
/// DSP-4 have more than 512 KB of fast ROM, and the one with a DSP-1 on such a board has 512 KB of slow ROM.
fn dsp(header: &[u8], map: Map, size: usize) -> Result<Nec, Error> {
    if map != Map::LoRom || size > 0x10_0000 {
        return Ok(Nec::Dsp1);
    }
    match header[0x18] {
        0 if size > 0x8_0000 && header[0x15] & 0x10 != 0 => Ok(Nec::Dsp4),
        0 => Ok(Nec::Dsp1),
        3 => Ok(Nec::Dsp3),
        5 => Ok(Nec::Dsp2),
        _ => Err(Error::Chip("DSP-2 or DSP-3")),
    }
}

/// How much RAM a Super FX has. The extended header says it, at $FFBD, and early games do not have
/// that header. They get 32 KB, as fullsnes has it for one of them. For others, it is a guess.
fn super_fx_ram(rom: &[u8], map: Map) -> usize {
    let at = map.header();
    match rom[at - 3] {
        size @ 1..=7 if rom[at + 0x1A] == 0x33 => 0x400 << size,
        _ => 0x8000,
    }
}

/// The video standard for a country code (fullsnes, "SNES Cartridge ROM Header"). Brazil's has
/// NTSC's timing. fullsnes has 12 as "Other variation (?)". It is PAL here, as Tintin in Tibet has
/// it, and only runs on a PAL console. Others that are not known are taken for NTSC, which is a guess.
fn video(country: u8) -> Video {
    match country {
        0x02..=0x0C | 0x11 | 0x12 => Video::Pal,
        _ => Video::Ntsc,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A ROM that says which of its 8 KB each byte is from, with a header and its checksum.
    pub(crate) fn rom(size: usize, map: Map, kind: u8, ram: u8) -> Vec<u8> {
        let mut rom: Vec<u8> = (0..size).map(|at| (at >> 13) as u8 ^ at as u8).collect();
        let at = map.header();
        rom[at..at + 21].copy_from_slice(b"A GAME OF OUR OWN    ");
        rom[at + 0x15] = 0x20 | map.modes()[0];
        rom[at + 0x16] = kind;
        rom[at + 0x17] = size.next_power_of_two().ilog2() as u8 - 10;
        rom[at + 0x18] = ram;
        rom[at + 0x19] = 1;
        rom[at + 0x3C..at + 0x3E].copy_from_slice(&[0x00, 0x80]);
        let start = repeated(map.rom(0x8000).unwrap(), size);
        rom[start] = 0x78;
        let sum = checksum(&rom, at);
        rom[at + 0x1C..at + 0x1E].copy_from_slice(&(!sum).to_le_bytes());
        rom[at + 0x1E..at + 0x20].copy_from_slice(&sum.to_le_bytes());
        rom
    }

    const KB: usize = 1024;
    const MB: usize = 1024 * KB;

    fn sizes(map: Map) -> &'static [usize] {
        match map {
            Map::LoRom => &[32 * KB, 256 * KB, MB, MB + MB / 2, 2 * MB, 3 * MB, 4 * MB],
            Map::HiRom => &[64 * KB, 512 * KB, MB + MB / 4, 3 * MB, 4 * MB],
            Map::ExHiRom => &[5 * MB, 6 * MB],
            Map::SlotLoRom => &[3 * MB],
        }
    }

    #[test]
    fn each_map_is_found_at_each_size_with_and_without_a_copiers_header() {
        for map in Map::ALL {
            for &size in sizes(map) {
                let rom = rom(size, map, 0, 0);
                let copied = [&[0xA5; COPIER][..], &rom].concat();
                for file in [&rom, &copied] {
                    let cartridge = Cartridge::load(file).expect("a game");
                    assert_eq!((cartridge.map(), cartridge.rom.len()), (map, size));
                    assert_eq!(cartridge.title(), "A GAME OF OUR OWN");
                }
            }
        }
    }

    #[test]
    fn a_game_without_a_checksum_is_still_found() {
        for map in Map::ALL {
            for &size in sizes(map) {
                let mut rom = rom(size, map, 0, 0);
                rom[map.header() + 0x1C..][..4].fill(0);
                assert_eq!(Cartridge::load(&rom).expect("a game").map(), map, "{size:X}");
            }
        }
    }

    #[test]
    fn what_is_no_game_is_refused() {
        assert_eq!(Cartridge::load(&[]).unwrap_err(), Error::Size(0));
        assert_eq!(Cartridge::load(&[0; 0x7FFF]).unwrap_err(), Error::Size(0x7FFF));
        assert_eq!(Cartridge::load(&vec![0; LARGEST + 1]).unwrap_err(), Error::Size(LARGEST + 1));
        for fill in [0x00, 0x20, 0x80, 0xFF] {
            for size in [0x8000, 0x1_0000, 0x10_0000, 0x50_0000] {
                assert_eq!(Cartridge::load(&vec![fill; size]).unwrap_err(), Error::NoHeader);
            }
        }
    }

    #[test]
    fn a_chip_that_is_not_there_is_named() {
        for (kind, sub, ram, name) in [(0x05, 0, 4, "DSP-2 or DSP-3"), (0xF5, 0x02, 3, "ST018")] {
            let mut rom = rom(MB, Map::LoRom, kind, ram);
            rom[0x7FBF] = sub;
            assert_eq!(Cartridge::load(&rom).unwrap_err(), Error::Chip(name));
        }
    }

    #[test]
    fn a_super_fx_has_the_ram_of_the_extended_header_or_32_kb() {
        for (maker, size, expected) in
            [(0x33, 5, 32), (0x33, 6, 64), (0x33, 0, 32), (0x33, 0xFF, 32), (0x01, 6, 32)]
        {
            let mut rom = rom(MB, Map::LoRom, 0x15, 0);
            (rom[0x7FDA], rom[0x7FBD]) = (maker, size);
            let cartridge = Cartridge::load(&rom).expect("a game");
            assert_eq!(cartridge.chip(), Some(ChipKind::SuperFx));
            assert_eq!(cartridge.battery().map(<[u8]>::len), Some(expected * KB));
        }
    }

    #[test]
    fn a_chip_is_found_by_the_kind_of_cartridge() {
        for (map, kind, sub, chip) in [
            (Map::LoRom, 0xF3, 0x10, ChipKind::Cx4),
            (Map::LoRom, 0x35, 0xFF, ChipKind::Sa1),
            (Map::LoRom, 0x03, 0xFF, ChipKind::Nec(Nec::Dsp1)),
            (Map::HiRom, 0x05, 0xFF, ChipKind::Nec(Nec::Dsp1)),
            (Map::LoRom, 0xF6, 0x01, ChipKind::Nec(Nec::St010)),
            (Map::LoRom, 0x25, 0xFF, ChipKind::Obc1),
            (Map::HiRom, 0x55, 0xFF, ChipKind::Srtc),
            (Map::LoRom, 0x43, 0xFF, ChipKind::Sdd1),
            (Map::HiRom, 0xF5, 0x00, ChipKind::Spc7110 { clock: false }),
            (Map::HiRom, 0xF9, 0x00, ChipKind::Spc7110 { clock: true }),
        ] {
            let mut rom = rom(MB, map, kind, 0);
            rom[map.header() - 1] = sub;
            assert_eq!(Cartridge::load(&rom).map(|c| c.chip()), Ok(Some(chip)));
        }
    }

    #[test]
    fn the_board_says_which_dsp_it_is() {
        // fullsnes' table of boards, and the headers of the games that have them.
        for (map, size, mode, ram, which) in [
            (Map::LoRom, MB, 0x20, 5, Nec::Dsp2),
            (Map::LoRom, MB, 0x30, 3, Nec::Dsp3),
            (Map::LoRom, MB, 0x30, 0, Nec::Dsp4),
            (Map::LoRom, MB, 0x20, 0, Nec::Dsp1),
            (Map::LoRom, MB / 2, 0x20, 0, Nec::Dsp1),
            (Map::LoRom, MB / 2, 0x30, 0, Nec::Dsp1),
            (Map::LoRom, MB + MB / 2, 0x30, 3, Nec::Dsp1),
            (Map::HiRom, MB, 0x31, 0, Nec::Dsp1),
            (Map::HiRom, MB, 0x31, 3, Nec::Dsp1),
            (Map::HiRom, MB, 0x31, 5, Nec::Dsp1),
        ] {
            let mut rom = rom(size, map, if ram == 0 { 3 } else { 5 }, ram);
            rom[map.header() + 0x15] = mode;
            let found = Cartridge::load(&rom).map(|c| c.chip());
            assert_eq!(found, Ok(Some(ChipKind::Nec(which))), "{size:X} {mode:X} {ram}");
        }
        // The ST011 is on the same board as the ST010, with half of the ROM.
        let mut rom = rom(MB / 2, Map::LoRom, 0xF6, 0);
        rom[0x7FBF] = 0x01;
        assert_eq!(Cartridge::load(&rom).unwrap_err(), Error::Chip("ST011"));
    }

    /// Each 32 KB has its number, and the sum is right.
    fn large(slot: bool) -> Cartridge {
        let mut rom = rom(3 * MB, Map::LoRom, 2, 5);
        if slot {
            rom[0x7FB2..0x7FB6].copy_from_slice(b"ZABJ");
            rom[0x7FDA] = 0x33;
        }
        for (number, bank) in rom.chunks_mut(0x8000).enumerate() {
            bank[0x123] = number as u8;
        }
        Cartridge::load(&rom).expect("a game")
    }

    #[test]
    fn a_large_lorom_cartridge_with_a_slot_for_data_has_its_rom_in_another_order() {
        // fullsnes, "LoROM/SpecialLoROM Mapping Notes". Without the slot, it is as any other.
        for slot in [true, false] {
            let cartridge = large(slot);
            assert_eq!(cartridge.map() == Map::SlotLoRom, slot);
            for bank in 0..0x100 {
                let number = match bank {
                    0x7E | 0x7F => None,
                    _ if !slot => Some(match bank & 0x7F {
                        // The third megabyte also takes the place of the fourth.
                        bank @ 0x60.. => bank - 0x20,
                        bank => bank,
                    }),
                    0x00..=0x3F | 0xA0..=0xBF => Some(bank & 0x3F),
                    0x80..=0x9F => Some(bank - 0x40),
                    _ => None,
                };
                let found = cartridge.read(bank << 16 | 0x8123).map(u32::from);
                assert_eq!(found, number, "{slot} {bank:02X}");
            }
            assert_eq!(cartridge.read(0xC0_0123).is_none(), slot);
            // The save memory is in the same banks.
            assert_eq!(cartridge.read(0x70_0000), Some(0xFF));
        }
    }

    #[test]
    fn only_three_megabytes_of_lorom_with_a_slot_are_in_that_order() {
        for (size, map, code, maker) in [
            (2 * MB, Map::LoRom, b"ZABJ", 0x33),
            (3 * MB, Map::LoRom, b"ZA  ", 0x33),
            (3 * MB, Map::LoRom, b"AZBJ", 0x33),
            (3 * MB, Map::LoRom, b"ZABJ", 0x01),
            (3 * MB, Map::HiRom, b"ZABJ", 0x33),
        ] {
            let mut rom = rom(size, map, 2, 5);
            let header = map.header();
            rom[header - 0xE..header - 0xA].copy_from_slice(code);
            rom[header + 0x1A] = maker;
            assert_eq!(Cartridge::load(&rom).map(|c| c.map()), Ok(map), "{code:?}");
        }
    }

    #[test]
    fn the_country_says_which_console_it_is() {
        // fullsnes' table. 12 has a question mark there, and the one game that is known to have it
        // refuses to run on an NTSC console.
        for country in 0..=0xFF {
            let pal = matches!(country, 0x02..=0x0C | 0x11 | 0x12);
            let mut rom = rom(MB, Map::LoRom, 0, 0);
            rom[0x7FD9] = country;
            let expected = if pal { Video::Pal } else { Video::Ntsc };
            assert_eq!(Cartridge::load(&rom).map(|c| c.video()), Ok(expected), "{country:02X}");
        }
    }

    #[test]
    fn an_odd_map_mode_alone_is_no_chip() {
        for mode in [0x22, 0x23, 0x32, 0x46, 0x52, 0x53] {
            let mut rom = rom(MB, Map::LoRom, 0, 0);
            rom[0x7FD5] = mode;
            let sum = checksum(&rom, 0x7FC0);
            rom[0x7FDC..0x7FDE].copy_from_slice(&(!sum).to_le_bytes());
            rom[0x7FDE..0x7FE0].copy_from_slice(&sum.to_le_bytes());
            assert_eq!(Cartridge::load(&rom).map(|c| c.map()), Ok(Map::LoRom), "{mode:02X}");
        }
    }

    #[test]
    fn lorom_has_32_kb_in_each_bank() {
        let rom = rom(4 * MB, Map::LoRom, 0, 0);
        let cartridge = Cartridge::load(&rom).unwrap();
        for (address, at) in [
            (0x00_8000, 0),
            (0x01_8123, 0x8123),
            (0x80_8000, 0),
            (0x40_0000, 0x20_0000),
            (0x40_8000, 0x20_0000),
            (0x7D_FFFF, 0x3E_FFFF),
            (0xFF_FFFF, 0x3F_FFFF),
        ] {
            assert_eq!(cartridge.read(address), Some(rom[at]), "{address:06X}");
        }
        for address in [0x00_0000, 0x00_7FFF, 0x3F_6000, 0x7E_8000, 0x7F_FFFF, 0x80_7FFF] {
            assert_eq!(cartridge.read(address), None, "{address:06X}");
        }
    }

    #[test]
    fn hirom_has_64_kb_in_each_bank_and_exhirom_has_two_halves() {
        let hi = rom(4 * MB, Map::HiRom, 0, 0);
        let cartridge = Cartridge::load(&hi).unwrap();
        for (address, at) in [
            (0x00_8000, 0x8000),
            (0x3F_FFFF, 0x3F_FFFF),
            (0x40_0000, 0),
            (0x7D_1234, 0x3D_1234),
            (0xC0_0000, 0),
            (0xFF_7FFF, 0x3F_7FFF),
        ] {
            assert_eq!(cartridge.read(address), Some(hi[at]), "{address:06X}");
        }
        let ex = rom(6 * MB, Map::ExHiRom, 0, 0);
        let cartridge = Cartridge::load(&ex).unwrap();
        for (address, at) in [
            (0x00_FFC0, 0x40_FFC0),
            (0x40_0000, 0x40_0000),
            (0x80_8000, 0x8000),
            (0xC0_0000, 0),
            (0xFF_FFFF, 0x3F_FFFF),
        ] {
            assert_eq!(cartridge.read(address), Some(ex[at]), "{address:06X}");
        }
    }

    #[test]
    fn the_rest_of_a_rom_repeats_after_its_larger_part() {
        // 3 parts: the third one is also the fourth.
        assert_eq!([0, 1, 2, 3, 4, 7].map(|at| repeated(at, 3)), [0, 1, 2, 2, 0, 2]);
        assert_eq!([3, 4, 5, 6, 7].map(|at| repeated(at, 5)), [3, 4, 4, 4, 4]);
        assert_eq!([3, 4, 5, 6, 7].map(|at| repeated(at, 6)), [3, 4, 5, 4, 5]);
        assert_eq!([4, 5, 6, 7].map(|at| repeated(at, 7)), [4, 5, 6, 6]);
        for size in 1..200 {
            assert!((0..size).all(|at| repeated(at, size) == at), "{size}");
            assert!((0..600).all(|at| repeated(at, size) < size), "{size}");
        }
    }

    #[test]
    fn the_checksum_is_that_of_the_repeated_rom() {
        for map in Map::ALL {
            for &size in sizes(map) {
                let rom = rom(size, map, 0, 0);
                let at = map.header();
                let sum = (0..size.next_power_of_two()).fold(0u16, |sum, address| {
                    let byte = match repeated(address, size).wrapping_sub(at + 0x1C) {
                        0 | 1 => 0xFF,
                        2 | 3 => 0,
                        _ => rom[repeated(address, size)],
                    };
                    sum.wrapping_add(byte.into())
                });
                assert_eq!(checksum(&rom, at), sum, "{map:?} {size:X}");
            }
        }
    }

    #[test]
    fn save_memory_is_where_its_map_has_it_and_repeats() {
        for (map, first, again, outside) in [
            (Map::LoRom, 0x70_0000, 0xF0_2000, 0x6F_0000),
            (Map::HiRom, 0x20_6000, 0xA1_6000, 0x1F_6000),
            (Map::ExHiRom, 0x80_6000, 0xBF_6000, 0x3F_6000),
        ] {
            let size = sizes(map)[1];
            let mut cartridge = Cartridge::load(&rom(size, map, 2, 3)).unwrap();
            assert_eq!(cartridge.battery().map(<[u8]>::len), Some(8 * KB));
            cartridge.write(first + 5, 0x42);
            cartridge.write(outside + 6, 0x43);
            assert_eq!(cartridge.read(again + 5), Some(0x42), "{map:?}");
            assert_ne!(cartridge.read(first + 6), Some(0x43), "{map:?}");
            let kept = cartridge.battery().unwrap().to_vec();
            let mut other = Cartridge::load(&rom(size, map, 2, 3)).unwrap();
            assert!(other.load_battery(&kept) && !other.load_battery(&kept[1..]));
            assert_eq!(other.read(first + 5), Some(0x42));
        }
    }

    #[test]
    fn rom_cannot_be_written_and_memory_without_a_battery_is_not_kept() {
        let file = rom(MB, Map::LoRom, 1, 1);
        let mut cartridge = Cartridge::load(&file).unwrap();
        cartridge.write(0x00_8000, !file[0]);
        assert_eq!(cartridge.read(0x00_8000), Some(file[0]));
        cartridge.write(0x70_0000, 0x42);
        assert_eq!(cartridge.read(0x70_0000), Some(0x42));
        assert_eq!(cartridge.battery(), None);
        assert!(!cartridge.load_battery(&[0; 2048]));
    }

    #[test]
    fn a_damaged_header_never_panics_or_makes_much_memory() {
        // Every value of each byte that is used, at each place.
        for map in Map::ALL {
            let mut file = rom(sizes(map)[0], map, 2, 3);
            for offset in (0x15..0x1A).chain(0x3C..0x3E) {
                let at = map.header() + offset;
                let before = file[at];
                for value in 0..=0xFF {
                    file[at] = value;
                    if let Ok(cartridge) = Cartridge::load(&file) {
                        assert!(cartridge.ram.len() <= 128 * KB);
                        (0..1 << 24).step_by(0x1FFF).for_each(|address| {
                            let _ = cartridge.read(address);
                        });
                    }
                }
                file[at] = before;
            }
        }
    }
}
