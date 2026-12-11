//! What the main processor is connected to, and time.
//!
//! **Time is in master clocks, and the main processor leads.** Each of its cycles first does what is
//! due ([`Bus::begin`], one comparison), then takes its 6, 8 or 12 clocks, and then reads or writes
//! at its end. When in a cycle that happens is not documented, so its end is a guess. What is
//! due is of two kinds:
//!
//! - **Events** only change what can be seen: a new line, the NMI's and the IRQ's flag, and the
//!   automatic reading of the pads. They can be brought up to date at any time ([`Bus::sync`]), and are
//!   before every register is used and before interrupts are sampled.
//! - **Pauses** stop the processor between two cycles: refresh, HDMA and DMA.
//!
//! The picture and the sound side catch up only when their registers are used, and at the end of a
//! frame. [`state`] has what that means for savestates.
//!
//! The documents are the Super Famicom Development Wiki's "Timing", "Memory Mapping", "Registers" and
//! "Open Bus" (anomie's documents, <https://wiki.superfamicom.org/timing>), the SNESdev Wiki's
//! "Timing", "MMIO registers" and "Open bus" (<https://snes.nesdev.org/wiki/MMIO_registers>),
//! and fullsnes (<https://problemkaputt.de/fullsnes.htm>), "SNES Timing H/V Events", "SNES PPU
//! Interrupts" and "SNES Unpredictable Things". These are guesses, as they do not say or differ:
//!
//! - It is the second version of the processor's chip, with the first one's times for refresh and
//!   HDMA. There are no others in the documents.
//! - The first cycle begins at clock 0.
//! - A read of TIMEUP in the first 4 clocks of its flag does not clear it. They say 4 to 8.
//! - A read of RDNMI when its flag is just set is as any other.
//! - $4218 to $421F all change at the end of the automatic reading, and turning it on or off while
//!   it runs does nothing.
//! - Main memory has one value everywhere when the console is turned on.

mod state;
pub(crate) mod wait;

use snes_65816::Interrupts;
use snes_ppu::{Beam, Ppu, Region};

use crate::cartridge::{Cartridge, PAGE_BITS, PAGES, Page, Video};
use crate::chip::{Chip, Direct, Left};
use crate::dma::Dma;
use crate::input::Pads;
use crate::math::Math;
use crate::msu1::Msu1Device;
use crate::sound::Sound;

/// Cloneable wrapper around an optional boxed [`Msu1Device`].
#[derive(Debug, Default)]
pub(crate) struct Msu1Slot(pub(crate) Option<Box<dyn Msu1Device>>);

impl Clone for Msu1Slot {
    fn clone(&self) -> Self {
        Self(self.0.as_ref().map(|dev| dev.clone_box()))
    }
}

/// A time that does not come.
const NEVER: u64 = u64::MAX;

/// The version of the processor's chip, as RDNMI has it.
const CPU_VERSION: u8 = 2;

const OFFSET: u32 = (1 << PAGE_BITS) - 1;
const MAIN_MEMORY: usize = 0x2_0000;

/// When things happen in a line, in clocks.
mod at {
    /// The picture chips' H-blank begins at dot 274, and ends at dot 1.
    pub const H_BLANK: u64 = 274 * 4;
    pub const H_BLANK_END: u64 = 4;
    /// RDNMI's flag, in the first line of V-blank.
    pub const NMI: u64 = 2;
    /// HDMA begins its tables, in line 0, and sends, in the lines of the picture.
    pub const HDMA_SETUP: u64 = 6 * 4;
    pub const HDMA: u64 = 278 * 4;
    /// The first refresh, and what each later one is the nearest to.
    pub const FIRST_REFRESH: u64 = 538;
    pub const REFRESH: u64 = 536;
    /// The earliest start of the automatic reading, in the first line of V-blank, and the first one's.
    pub const PADS: u64 = 130;
    pub const FIRST_PADS: u64 = 298;
}

const REFRESH_CLOCKS: u64 = 40;
/// How long the automatic reading takes, and what its starts are multiples of.
const PADS_CLOCKS: u64 = 4224;
const PADS_GRID: u64 = 256;
/// How long TIMEUP's flag cannot be cleared.
const TIMEUP_HELD: u64 = 4;

/// Packed page table entry (`start | kind | speed`), combining address mapping and bus speed in
/// one 4-byte lookup (8 KB total for all 2,048 pages).
///
/// - Bits `0..4`: access clocks (`6`, `8`, or `0` for `$4000-$5FFF` variable-speed register page).
/// - Bits `4..8`: `KIND_*` tag.
/// - Bits `13..32`: page-aligned start offset in main memory, ROM, or RAM (`start & OFFSET == 0`).
pub(super) const SPEED_MASK: u32 = 0x0F;
pub(super) const KIND_MASK: u32 = 0xF0;
pub(super) const START_MASK: u32 = !OFFSET;

pub(super) const KIND_MAIN: u32 = 0x00;
pub(super) const KIND_ROM: u32 = 0x10;
pub(super) const KIND_CHIP_ROM: u32 = 0x20;
pub(super) const KIND_RAM: u32 = 0x30;
pub(super) const KIND_CHIP_RAM: u32 = 0x40;
pub(super) const KIND_REGISTERS: u32 = 0x50;
pub(super) const KIND_CHIP: u32 = 0x60;
pub(super) const KIND_CHIP_NEW: u32 = 0x70;
pub(super) const KIND_OPEN: u32 = 0x80;
/// ROM page whose size is not a full 8 KB (only possible for non-page-multiple ROM sizes).
pub(super) const KIND_ROM_PARTIAL: u32 = 0x90;

#[inline(always)]
pub(super) fn clocks_from(entry: u32, address: u32) -> u64 {
    match entry & SPEED_MASK {
        0 if address & 0xFE00 == 0x4000 => 12,
        0 => 6,
        clocks => u64::from(clocks),
    }
}

/// What a page of addresses has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// Main memory from here on.
    Main(u32),
    Rom(u32),
    Ram(u32),
    /// Registers, and what is open between them.
    Registers,
    /// The cartridge's chip.
    Chip,
    /// The ROM from here on while the chip leaves it to the main processor ([`Bus::chip_left`]), and
    /// otherwise the chip.
    ChipRom(u32),
    /// The same for the RAM.
    ChipRam(u32),
    /// [`Place::ChipRom`] somewhere else, as the chip's banks have changed. The next read finds where.
    #[cfg(test)]
    ChipNew,
    Open,
}

impl Place {
    /// What a page has that the chip answers for.
    fn of_chip(chip: &Chip, cartridge: &Cartridge, address: u32) -> Self {
        match chip.direct(address, cartridge.rom_size(), cartridge.ram_size()) {
            Some(Direct::Rom(start)) => Self::ChipRom(start),
            Some(Direct::Ram(start)) => Self::ChipRam(start),
            None => Self::Chip,
        }
    }

    fn encode(self, rom_size: usize) -> u32 {
        match self {
            Self::Main(start) => {
                debug_assert_eq!(start & OFFSET, 0);
                start | KIND_MAIN
            }
            Self::Rom(start) => {
                debug_assert_eq!(start & OFFSET, 0);
                if start as usize + (1 << PAGE_BITS) <= rom_size {
                    start | KIND_ROM
                } else {
                    start | KIND_ROM_PARTIAL
                }
            }
            Self::Ram(start) => {
                debug_assert_eq!(start & OFFSET, 0);
                start | KIND_RAM
            }
            Self::Registers => KIND_REGISTERS,
            Self::Chip => KIND_CHIP,
            Self::ChipRom(start) => {
                debug_assert_eq!(start & OFFSET, 0);
                debug_assert!(start as usize + (1 << PAGE_BITS) <= rom_size);
                start | KIND_CHIP_ROM
            }
            Self::ChipRam(start) => {
                debug_assert_eq!(start & OFFSET, 0);
                start | KIND_CHIP_RAM
            }
            #[cfg(test)]
            Self::ChipNew => KIND_CHIP_NEW,
            Self::Open => KIND_OPEN,
        }
    }

    #[cfg(test)]
    fn decode(entry: u32) -> Self {
        let start = entry & START_MASK;
        match entry & KIND_MASK {
            KIND_MAIN => Self::Main(start),
            KIND_ROM | KIND_ROM_PARTIAL => Self::Rom(start),
            KIND_RAM => Self::Ram(start),
            KIND_REGISTERS => Self::Registers,
            KIND_CHIP => Self::Chip,
            KIND_CHIP_ROM => Self::ChipRom(start),
            KIND_CHIP_RAM => Self::ChipRam(start),
            KIND_CHIP_NEW => Self::ChipNew,
            _ => Self::Open,
        }
    }
}

/// A line, for finding IRQs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    number: u16,
    start: u64,
    /// One of the two kinds of lines in which dot 153 has no IRQ.
    skips_153: bool,
}

/// Everything but the main processor itself.
#[derive(Clone, Debug)]
pub struct Bus {
    /// The master clock, from when the console was turned on.
    pub(crate) clock: u64,
    /// When something is next due before a cycle. It can be too early, and never too late.
    next: u64,
    /// The same without a DMA that waits to start.
    pause: u64,
    /// When the next event is.
    event: u64,
    /// The main processor's cycles, which the multiplier counts.
    cycles: u64,
    /// The last byte on the main processor's bus.
    pub(crate) open_bus: u8,
    main: Box<[u8; MAIN_MEMORY]>,
    /// WMADD.
    main_address: u32,
    /// Packed place + access speed per 8 KB page (`start | KIND_* | speed`).
    pages: Box<[u32; PAGES]>,

    pub(crate) cartridge: Cartridge,
    pub(crate) chip: Option<Chip>,
    /// When its interrupt can next change, and what it was then.
    chip_at: u64,
    chip_irq: bool,
    /// The memory that it leaves to the main processor. [`Bus::places`] fits its banks.
    chip_left: Left,
    /// Whether the game may have changed the cartridge's clock since [`Bus::clock_battery`].
    pub(crate) clock_written: bool,
    pub(crate) ppu: Ppu,
    pub(crate) sound: Sound,
    pub(crate) pads: Pads,
    pub(crate) dma: Dma,
    math: Math,

    line: Line,
    previous: Line,
    line_end: u64,
    vblank: bool,
    /// How many pictures were finished.
    pub(crate) frames: u64,
    /// NMITIMEN, WRIO, HTIME and VTIME.
    enabled: u8,
    io: u8,
    h_time: u16,
    v_time: u16,
    nmi_at: u64,
    /// RDNMI's flag, and the processor's own latch, which an edge sets.
    nmi_flag: bool,
    nmi_line: bool,
    nmi_latch: bool,
    irq_at: u64,
    /// TIMEUP's flag, and when it was set.
    irq_flag: bool,
    irq_since: u64,
    refresh_at: u64,
    last_refresh: u64,
    hdma_at: u64,
    pads_at: u64,
    /// When the last automatic reading began, if there was one since power-on or reset.
    last_pads: Option<u64>,
    /// HVBJOY's lowest bit.
    pads_busy: bool,
    joypads: [u16; 2],
    /// Optional MSU-1 expansion device mapped at `$2000-$2007` (not saved).
    pub(crate) msu1: Msu1Slot,
    /// Optional extra VBlank scanlines for CPU overclock (`0` = stock hardware, not saved).
    pub(crate) extra_scanlines: u16,
    /// Remaining extra VBlank scanlines in the current frame (not saved).
    pub(crate) extra_vblank_left: u16,
}

impl Bus {
    /// A console that was just turned on.
    pub(crate) fn new(cartridge: Cartridge, video: Video, fill: u8, chip: Option<Chip>) -> Self {
        Self::new_with_ram(cartridge, video, Box::new([fill; MAIN_MEMORY]), chip)
    }

    /// A console that was just turned on with explicit initial 128 KiB main memory.
    pub(crate) fn new_with_ram(
        cartridge: Cartridge,
        video: Video,
        main: Box<[u8; MAIN_MEMORY]>,
        chip: Option<Chip>,
    ) -> Self {
        let region = match video {
            Video::Ntsc => Region::Ntsc,
            Video::Pal => Region::Pal,
        };
        let line = Line { number: 0, start: 0, skips_153: false };
        let mut bus = Self {
            clock: 0,
            next: 0,
            pause: 0,
            event: 0,
            cycles: 0,
            open_bus: 0,
            main,
            main_address: 0,
            pages: Box::new([KIND_OPEN | 8; PAGES]),
            chip,
            chip_at: NEVER,
            chip_irq: false,
            chip_left: Left::default(),
            clock_written: true,
            cartridge,
            ppu: Ppu::new(region),
            sound: Sound::new(video),
            pads: Pads::default(),
            dma: Dma::new(),
            math: Math::new(),
            line,
            previous: line,
            line_end: 0,
            vblank: false,
            frames: 0,
            enabled: 0,
            io: 0xFF,
            h_time: 0x1FF,
            v_time: 0x1FF,
            nmi_at: NEVER,
            nmi_flag: false,
            nmi_line: false,
            nmi_latch: false,
            irq_at: NEVER,
            irq_flag: false,
            irq_since: 0,
            refresh_at: at::FIRST_REFRESH,
            last_refresh: 0,
            hdma_at: at::HDMA_SETUP,
            pads_at: NEVER,
            last_pads: None,
            pads_busy: false,
            joypads: [0; 2],
            msu1: Msu1Slot::default(),
            extra_scanlines: 0,
            extra_vblank_left: 0,
        };
        bus.line_end = u64::from(bus.ppu.line_clocks(0));
        bus.chip_left = bus.chip.as_ref().map(Chip::left).unwrap_or_default();
        bus.map();
        bus.set_fast_rom(false);
        bus.look_at_chip();
        bus
    }

    /// The reset button. The console starts again at line 0, and memory stays as it is.
    pub(crate) fn reset(&mut self) {
        // All parts are reset at the same time.
        self.catch_up();
        if let Some(chip) = &mut self.chip {
            chip.reset(self.clock);
        }
        if let Some(msu1) = self.msu1.0.as_mut() {
            msu1.reset();
        }
        self.extra_vblank_left = 0;
        self.sound.reset(self.clock);
        self.ppu.reset();
        self.dma.reset();
        self.pads.write_strobe(false);
        let line = Line { number: 0, start: self.clock, skips_153: false };
        (self.line, self.previous) = (line, line);
        self.line_end = self.clock + u64::from(self.ppu.line_clocks(0));
        self.vblank = false;
        self.main_address = 0;
        (self.enabled, self.io) = (0, 0xFF);
        (self.nmi_at, self.irq_at, self.pads_at) = (NEVER, NEVER, NEVER);
        // WRIO's highest bit is also the picture chips' latch pin.
        self.ppu.set_latch_pin(true, Beam::new(0, 0));
        (self.nmi_flag, self.nmi_line, self.nmi_latch, self.irq_flag) =
            (false, false, false, false);
        (self.pads_busy, self.joypads) = (false, [0; 2]);
        self.refresh_at = self.clock + at::FIRST_REFRESH;
        self.hdma_at = self.clock + at::HDMA_SETUP;
        self.last_pads = None;
        self.set_fast_rom(false);
        self.look_at_chip();
    }

    fn map(&mut self) {
        let rom_size = self.cartridge.rom_size();
        for (page, slot) in self.pages.iter_mut().enumerate() {
            let address = (page << PAGE_BITS) as u32;
            let (bank, low) = (address >> 16, address & 0xFFFF);
            let chip = self.chip.as_ref().filter(|chip| chip.answers(address));
            let chip = chip.map(|chip| Place::of_chip(chip, &self.cartridge, address));
            let place = match (bank, low) {
                (0x7E..=0x7F, _) => Place::Main(address & 0x1_FFFF),
                (0x00..=0x3F | 0x80..=0xBF, 0x0000) => Place::Main(0),
                (0x00..=0x3F | 0x80..=0xBF, 0x2000 | 0x4000) => Place::Registers,
                _ if chip.is_some() => chip.unwrap_or(Place::Chip),
                // Where a chip that has the cartridge answers nothing, there is nothing. It can
                // be behind, or keep the ROM or the RAM for itself.
                _ if self.chip.as_ref().is_some_and(Chip::has_cartridge) => Place::Open,
                _ => match self.cartridge.page(address) {
                    Page::Rom(start) => Place::Rom(start),
                    Page::Ram(start) => Place::Ram(start),
                    Page::Nothing => Place::Open,
                },
            };
            *slot = place.encode(rom_size) | (*slot & SPEED_MASK);
        }
    }

    /// Writes MEMSEL ("Memory Mapping").
    fn set_fast_rom(&mut self, fast: bool) {
        for (page, slot) in self.pages.iter_mut().enumerate() {
            let address = (page << PAGE_BITS) as u32;
            let (bank, low) = (address >> 16, address & 0xFFFF);
            let speed: u32 = match (bank, low) {
                (0x00..=0x3F | 0x80..=0xBF, 0x2000) => 6,
                (0x00..=0x3F | 0x80..=0xBF, 0x4000) => 0,
                (0x80..=0xBF, 0x8000..) | (0xC0..=0xFF, _) if fast => 6,
                _ => 8,
            };
            *slot = (*slot & !SPEED_MASK) | speed;
        }
    }

    // Time.

    /// Works out when something is next due, after any of the times has changed.
    pub(crate) fn arm(&mut self) {
        self.event =
            self.line_end.min(self.nmi_at).min(self.irq_at).min(self.pads_at).min(self.chip_at);
        let hdma = if self.dma.hdma == 0 && self.hdma_at != self.line.start + at::HDMA_SETUP {
            NEVER
        } else {
            self.hdma_at
        };
        self.pause = self.event.min(self.refresh_at).min(hdma);
        self.next = if self.dma.started != 0 { 0 } else { self.pause };
    }

    /// The first time at which a DMA has to look up.
    pub(crate) fn next_pause(&self) -> u64 {
        self.pause
    }

    /// Begins a cycle of the main processor, and takes its clocks.
    #[inline(always)]
    fn begin(&mut self, clocks: u64) {
        if self.clock >= self.next {
            self.due(clocks);
        }
        self.clock += clocks;
        self.cycles += 1;
    }

    /// Does all that is due before a cycle of so many clocks.
    #[cold]
    #[inline(never)]
    fn due(&mut self, clocks: u64) {
        self.pause_dma();
        if self.dma.started != 0 {
            if self.dma.delay != 0 {
                self.dma.delay -= 1;
            } else {
                self.run_dma(clocks);
                // What came up at its end.
                self.pause_dma();
            }
        }
        self.arm();
    }

    /// Does what is due, but for DMA. It also comes in the middle of one.
    pub(crate) fn pause_dma(&mut self) {
        while self.clock >= self.pause {
            self.sync();
            if self.clock >= self.refresh_at {
                self.last_refresh = self.refresh_at;
                self.refresh_at = NEVER;
                self.clock += REFRESH_CLOCKS;
            } else if self.clock >= self.hdma_at {
                let is_setup = self.hdma_at == self.line.start + at::HDMA_SETUP;
                self.hdma_at = if is_setup { self.line.start + at::HDMA } else { NEVER };
                if is_setup {
                    self.set_up_hdma();
                } else {
                    self.run_hdma();
                }
            }
            self.arm();
        }
    }

    /// Brings all events up to now, in their order.
    #[inline]
    pub(crate) fn sync(&mut self) {
        while self.clock >= self.event {
            self.run_event();
        }
    }

    #[cold]
    fn run_event(&mut self) {
        let now = self.event;
        if now == self.line_end {
            self.start_line();
        } else if now == self.nmi_at {
            self.nmi_at = NEVER;
            self.nmi_flag = true;
            self.update_nmi();
        } else if now == self.irq_at {
            self.irq_flag = true;
            self.irq_since = now;
            self.find_irq(now + 1);
        } else if now == self.chip_at {
            self.run_chip_event();
        } else if self.pads_busy {
            self.pads_busy = false;
            self.pads_at = NEVER;
            self.joypads = self.pads.finish_automatic();
        } else {
            self.last_pads = Some(now);
            self.pads_at = NEVER;
            if self.enabled & 0x01 != 0 {
                self.pads_busy = true;
                self.pads_at = now + PADS_CLOCKS;
                self.pads.start_automatic();
            }
        }
        self.arm();
    }

    fn start_line(&mut self) {
        let start = self.line_end;
        let was_vblank = self.vblank;
        if self.line.number + 1 >= self.ppu.frame_lines() && self.extra_vblank_left > 0 {
            self.extra_vblank_left -= 1;
            let clocks = 1364u64;
            self.line_end = start + clocks;
            self.previous = self.line;
            self.line = Line { number: self.line.number, start, skips_153: false };
            self.hdma_at = NEVER;
            let steps = (start + at::REFRESH - self.last_refresh + 4) / 8;
            self.refresh_at = self.last_refresh + steps * 8;
            self.find_irq(start);
            return;
        }
        let number = match self.line.number + 1 {
            number if number < self.ppu.frame_lines() => number,
            _ => 0,
        };
        if number == 0 {
            self.ppu.start_frame();
        }
        self.vblank = number != 0 && (was_vblank || number >= self.ppu.vblank_line());
        let clocks = u64::from(self.ppu.line_clocks(number));
        self.line_end = start + clocks;
        self.previous = self.line;
        let skips_153 = number + 1 == self.ppu.frame_lines() || clocks < 1364;
        self.line = Line { number, start, skips_153 };

        if self.vblank && !was_vblank {
            self.frames += 1;
            self.extra_vblank_left = self.extra_scanlines;
            self.nmi_at = start + at::NMI;
            self.pads_at = match self.last_pads {
                None => start + at::FIRST_PADS,
                // The first multiple of 256 clocks after the last one that is late enough.
                Some(last) => {
                    let steps = (start + at::PADS).saturating_sub(last).div_ceil(PADS_GRID);
                    last + steps * PADS_GRID
                }
            };
        }
        if number == 0 {
            self.nmi_flag = false;
            self.update_nmi();
        }
        self.hdma_at = match number {
            0 => start + at::HDMA_SETUP,
            _ if self.vblank => NEVER,
            _ => start + at::HDMA,
        };
        // The nearest multiple of 8 clocks after the last one.
        let steps = (start + at::REFRESH - self.last_refresh + 4) / 8;
        self.refresh_at = self.last_refresh + steps * 8;
        self.find_irq(start);
    }

    /// Brings all parts up to now. Nothing that follows depends on it. At the end of a frame, it
    /// finishes what a front end uses: the picture, the sound and the memory that is kept, which a
    /// chip can change.
    pub(crate) fn catch_up(&mut self) {
        self.sync();
        self.ppu.catch_up(self.beam());
        self.sound.catch_up(self.clock);
        self.run_chip();
    }

    /// Brings the chip up to now.
    fn run_chip(&mut self) {
        if let Some(chip) = &mut self.chip {
            let (rom, ram) = self.cartridge.memories();
            chip.run_to(self.clock, rom, ram);
            self.look_at_chip();
        }
    }

    /// The chip's next event has come.
    fn run_chip_event(&mut self) {
        if let Some(chip) = &mut self.chip {
            let (rom, ram) = self.cartridge.memories();
            chip.run_event(self.clock, rom, ram);
            self.look_at_chip();
        }
    }

    /// Something outside of the console changes the cartridge's RAM.
    pub(crate) fn forget_ram(&mut self) {
        self.run_chip();
        if let Some(chip) = &mut self.chip {
            chip.forget();
        }
        self.look_at_chip();
    }

    /// Takes the chip's interrupt, when it can next change, and what the chip leaves to the main
    /// processor. The time is never now, so that time goes on.
    fn look_at_chip(&mut self) {
        if let Some(chip) = &self.chip {
            self.chip_irq = chip.irq();
            self.chip_at = chip.next_event().map_or(NEVER, |time| time.max(self.clock + 1));
            let left = chip.left();
            let before = std::mem::replace(&mut self.chip_left, left);
            if left.banks != before.banks {
                self.change_banks();
            }
        }
        self.arm();
    }

    /// The ROM is somewhere else. Some games do this often, and then use only a few of these pages.
    #[cold]
    fn change_banks(&mut self) {
        for slot in self.pages.iter_mut() {
            if *slot & KIND_MASK == KIND_CHIP_ROM {
                *slot = KIND_CHIP_NEW | (*slot & SPEED_MASK);
            }
        }
    }

    /// Reads a page for the first time since then.
    #[cold]
    #[inline(never)]
    fn read_new_page(&mut self, address: u32) -> u8 {
        if let Some(chip) = &self.chip {
            let page = (address >> PAGE_BITS) as usize & (PAGES - 1);
            let encoded = Place::of_chip(chip, &self.cartridge, address & !OFFSET)
                .encode(self.cartridge.rom_size());
            self.pages[page] = encoded | (self.pages[page] & SPEED_MASK);
        }
        self.read_chip(address)
    }

    #[inline(never)]
    fn read_chip(&mut self, address: u32) -> u8 {
        let Some(chip) = &mut self.chip else { return self.open_bus };
        let plain = chip.waits(self.clock) || chip.is_plain(address);
        let (rom, ram) = self.cartridge.memories();
        let value = chip.read(address, self.clock, rom, ram).unwrap_or(self.open_bus);
        if !plain {
            self.look_at_chip();
        }
        value
    }

    #[inline(never)]
    /// The byte that the chip gives to a DMA, if it does that.
    pub(crate) fn dma_from_chip(&mut self, channel: usize, address: u32) -> Option<u8> {
        let (rom, _) = self.cartridge.memories();
        self.chip.as_mut()?.dma_read(channel, address, rom)
    }

    fn write_chip(&mut self, address: u32, value: u8) {
        if let Some(chip) = &mut self.chip {
            self.clock_written |= chip.is_clock(address);
            let plain = chip.is_plain(address);
            let (rom, ram) = self.cartridge.memories();
            chip.write(address, value, self.clock, rom, ram);
            if !plain {
                self.look_at_chip();
            }
        }
    }

    fn beam(&self) -> Beam {
        Beam::new(self.line.number, (self.clock - self.line.start) as u16)
    }

    // Interrupts.

    /// An NMI comes when both the flag and its switch are on, and they were not before.
    fn update_nmi(&mut self) {
        let line = self.nmi_flag && self.enabled & 0x80 != 0;
        self.nmi_latch |= line && !self.nmi_line;
        self.nmi_line = line;
    }

    /// When a line has its IRQ, if it has one.
    fn irq_in(&self, line: Line, before: Line) -> Option<u64> {
        let (by_h, by_v) = (self.enabled & 0x10 != 0, self.enabled & 0x20 != 0);
        let h = if by_h { self.h_time } else { 0 };
        if !(by_h || by_v) || h > 339 || by_v && self.v_time != line.number {
            return None;
        }
        if h == 153 && line.skips_153 {
            return None;
        }
        Some(match h {
            0 if line.start == before.start => line.start + 10,
            0 => before.start + 1374,
            _ => line.start + 14 + 4 * u64::from(h),
        })
    }

    /// Finds the next IRQ at or after a time. The end of a line's IRQs can be in the next line, so the line
    /// before counts too. It is found again for each new line.
    fn find_irq(&mut self, from: u64) {
        // Which line was before the last one does not matter: its first dot is over.
        let last = match self.h_time {
            0 => None,
            _ if self.enabled & 0x10 == 0 => None,
            _ => self.irq_in(self.previous, self.previous),
        };
        let this = self.irq_in(self.line, self.previous);
        let next = [last, this].into_iter().flatten().filter(|&time| time >= from).min();
        self.irq_at = next.unwrap_or(NEVER);
    }

    fn write_enabled(&mut self, value: u8) {
        self.enabled = value;
        if value & 0x30 == 0 {
            self.irq_flag = false;
        }
        self.update_nmi();
        self.change_irq();
    }

    /// After a change of the IRQ's settings. One at this very clock still comes.
    fn change_irq(&mut self) {
        self.find_irq(self.clock);
        self.arm();
    }

    // Memory.

    /// Reads a byte, without its time.
    #[inline(always)]
    pub(crate) fn load(&mut self, address: u32) -> u8 {
        let entry = self.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)];
        self.load_entry(entry, address)
    }

    #[inline(always)]
    fn load_entry(&mut self, entry: u32, address: u32) -> u8 {
        let offset = address & OFFSET;
        match entry & KIND_MASK {
            KIND_MAIN => self.main[((entry & START_MASK) | offset) as usize & (MAIN_MEMORY - 1)],
            KIND_ROM => self.cartridge.rom_byte((entry & START_MASK) | offset),
            KIND_CHIP_ROM if self.chip_left.rom => {
                self.cartridge.rom_byte((entry & START_MASK) | offset)
            }
            _ => self.load_other(entry, address),
        }
    }

    /// Reads a byte that is not in main memory or the ROM.
    #[inline(never)]
    pub(super) fn load_other(&mut self, entry: u32, address: u32) -> u8 {
        match entry & KIND_MASK {
            KIND_RAM => self.cartridge.ram((entry & START_MASK) | (address & OFFSET)),
            KIND_REGISTERS => self.read_register(address as u16),
            KIND_CHIP_RAM if self.chip_left.ram => {
                self.cartridge.ram((entry & START_MASK) | (address & OFFSET))
            }
            KIND_CHIP | KIND_CHIP_ROM | KIND_CHIP_RAM => self.read_chip(address),
            KIND_CHIP_NEW => self.read_new_page(address),
            KIND_ROM_PARTIAL => self
                .cartridge
                .rom((entry & START_MASK) | (address & OFFSET))
                .unwrap_or(self.open_bus),
            _ => self.open_bus,
        }
    }

    /// Writes a byte, without its time.
    #[inline(always)]
    pub(crate) fn store(&mut self, address: u32, value: u8) {
        let entry = self.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)];
        self.store_entry(entry, address, value);
    }

    #[inline(always)]
    fn store_entry(&mut self, entry: u32, address: u32, value: u8) {
        let offset = address & OFFSET;
        if entry & KIND_MASK == KIND_MAIN {
            self.main[((entry & START_MASK) | offset) as usize & (MAIN_MEMORY - 1)] = value;
        } else {
            self.store_other(entry, address, value);
        }
    }

    /// Writes a byte that is not in main memory.
    #[inline(never)]
    pub(super) fn store_other(&mut self, entry: u32, address: u32, value: u8) {
        match entry & KIND_MASK {
            KIND_RAM => self.cartridge.set_ram((entry & START_MASK) | (address & OFFSET), value),
            KIND_REGISTERS => self.write_register(address as u16, value),
            KIND_CHIP_RAM if self.chip_left.ram => {
                self.cartridge.set_ram((entry & START_MASK) | (address & OFFSET), value);
            }
            KIND_CHIP | KIND_CHIP_ROM | KIND_CHIP_RAM | KIND_CHIP_NEW => {
                self.write_chip(address, value);
            }
            _ => {}
        }
    }

    #[inline(always)]
    fn clocks(&self, address: u32) -> u64 {
        clocks_from(self.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)], address)
    }

    #[inline(never)]
    fn read_register(&mut self, address: u16) -> u8 {
        self.sync();
        let open = self.open_bus;
        match address {
            0x2000..=0x2007 if self.msu1.0.is_some() => {
                self.msu1.0.as_mut().map_or(open, |msu1| msu1.read((address & 7) as u8))
            }
            0x2100..=0x21FF => self.read_b(address as u8),
            0x4016 => open & 0xFC | self.pads.read(0),
            // Three bits are always set.
            0x4017 => open & 0xE0 | 0x1C | self.pads.read(1),
            0x4210 => {
                let flag = u8::from(self.nmi_flag) << 7;
                self.nmi_flag = false;
                self.update_nmi();
                flag | open & 0x70 | CPU_VERSION
            }
            0x4211 => {
                // **It only shows the console's own timer.** "Timing" says that it also shows the
                // cartridge's line, but games show that it does not. The Super FX in Stunt Race FX
                // still asks for its interrupt then. If that is shown, the game stops early, and so
                // does Wild Trax. Otherwise, all three releases go on. Of 80 files with a Super FX
                // or an SA-1, no other one gave another number of pictures.
                let flag = u8::from(self.irq_flag) << 7;
                if self.clock >= self.irq_since + TIMEUP_HELD {
                    self.irq_flag = false;
                }
                flag | open & 0x7F
            }
            0x4212 => {
                let clock = self.clock - self.line.start;
                let h_blank = !(at::H_BLANK_END..at::H_BLANK).contains(&clock);
                u8::from(self.vblank) << 7
                    | u8::from(h_blank) << 6
                    | open & 0x3E
                    | u8::from(self.pads_busy)
            }
            // No device pulls the two lines low.
            0x4213 => self.io,
            0x4214..=0x4217 => self.math.read(address, self.cycles),
            0x4218..=0x421B => {
                let pad = self.joypads[usize::from(address >> 1 & 1)].to_le_bytes();
                pad[usize::from(address & 1)]
            }
            0x421C..=0x421F => 0,
            0x4300..=0x437F => self.dma.read(address).unwrap_or(open),
            _ if self.has_chip_register(address) => self.read_chip(address.into()),
            _ => open,
        }
    }

    #[inline(never)]
    fn write_register(&mut self, address: u16, value: u8) {
        self.sync();
        match address {
            0x2000..=0x2007 if self.msu1.0.is_some() => {
                if let Some(msu1) = self.msu1.0.as_mut() {
                    msu1.write((address & 7) as u8, value);
                }
            }
            0x2100..=0x21FF => self.write_b(address as u8, value),
            0x4016 => self.pads.write_strobe(value & 1 != 0),
            0x4200 => self.write_enabled(value),
            0x4201 => {
                self.io = value;
                // It latches the counters one dot later than a read of $2137 would.
                let last = (self.line_end - self.line.start - 1) as u16;
                let beam = self.beam();
                let at = Beam::new(beam.line, (beam.clock + 4).min(last));
                self.ppu.set_latch_pin(value & 0x80 != 0, at);
            }
            0x4202..=0x4206 => self.math.write(address, value, self.cycles),
            0x4207..=0x420A => {
                let time = if address < 0x4209 { &mut self.h_time } else { &mut self.v_time };
                *time = match address & 1 {
                    1 => *time & 0x100 | u16::from(value),
                    _ => *time & 0x0FF | u16::from(value & 1) << 8,
                };
                self.change_irq();
            }
            0x420B => {
                self.dma.start(value);
                self.arm();
            }
            0x420C => {
                // `$420C` is always a 6-clock CPU cycle, so `hdma_at` would have fired before this
                // write iff this cycle started at or after `hdma_at`.
                if self.dma.hdma == 0
                    && self.hdma_at != self.line.start + at::HDMA_SETUP
                    && self.clock >= self.hdma_at.saturating_add(6)
                {
                    self.hdma_at = NEVER;
                }
                self.dma.hdma = value;
                self.arm();
            }
            0x420D => self.set_fast_rom(value & 1 != 0),
            0x4300..=0x437F => {
                self.dma.write(address, value);
                if let Some(chip) = &mut self.chip {
                    chip.watch_dma(address, value);
                }
            }
            _ if self.has_chip_register(address) => self.write_chip(address.into(), value),
            _ => {}
        }
    }

    fn has_chip_register(&self, address: u16) -> bool {
        self.chip.as_ref().is_some_and(|chip| chip.has_register(address))
    }

    /// The HVBJOY (`$4212`) status bits at `clock`, assuming events up to `clock` are in sync.
    #[inline]
    pub(super) fn hvbjoy_bits_at(&self, clock: u64) -> u8 {
        let line_clock = clock - self.line.start;
        let h_blank = !(at::H_BLANK_END..at::H_BLANK).contains(&line_clock);
        u8::from(self.vblank) << 7 | u8::from(h_blank) << 6 | u8::from(self.pads_busy)
    }

    /// The next clock at which H-blank (bit 6 of HVBJOY) changes within the current line.
    #[inline]
    pub(super) fn hvbjoy_edge(&self) -> u64 {
        let line_clock = self.clock - self.line.start;
        if line_clock < at::H_BLANK_END {
            self.line.start + at::H_BLANK_END
        } else if line_clock < at::H_BLANK {
            self.line.start + at::H_BLANK
        } else {
            self.line_end
        }
    }

    /// Ensures a running Super FX has looked ahead and updates `chip_at`/`next`.
    /// When `require_no_irq` is true, returns `0` if the GSU's raw IRQ flag is set.
    pub(super) fn gsu_still_until(&mut self, require_no_irq: bool) -> u64 {
        let Some(chip) = &mut self.chip else { return 0 };
        if require_no_irq && chip.gsu_status_byte(0x3031).is_none() {
            return 0;
        }
        let (rom, ram) = self.cartridge.memories();
        let until = chip.gsu_still_until(self.clock, require_no_irq, rom, ram);
        self.look_at_chip();
        until
    }

    /// Reads from the B-bus, $2100 to $21FF.
    pub(crate) fn read_b(&mut self, address: u8) -> u8 {
        self.sync();
        match address {
            0x00..=0x3F => self.ppu.read(address, self.beam(), self.open_bus),
            0x40..=0x7F => self.sound.read_port(address.into(), self.clock),
            0x80 => {
                let value = self.main[self.main_address as usize % MAIN_MEMORY];
                self.move_main_address();
                value
            }
            _ => self.open_bus,
        }
    }

    /// Writes to the B-bus.
    pub(crate) fn write_b(&mut self, address: u8, value: u8) {
        self.sync();
        let byte = u32::from(value);
        match address {
            0x00..=0x3F => self.ppu.write(address, value, self.beam()),
            0x40..=0x7F => self.sound.write_port(address.into(), value, self.clock),
            0x80 => {
                self.main[self.main_address as usize % MAIN_MEMORY] = value;
                self.move_main_address();
            }
            0x81 => self.main_address = self.main_address & 0x1_FF00 | byte,
            0x82 => self.main_address = self.main_address & 0x1_00FF | byte << 8,
            0x83 => self.main_address = self.main_address & 0x0_FFFF | (byte & 1) << 16,
            _ => {}
        }
    }

    fn move_main_address(&mut self) {
        self.main_address = (self.main_address + 1) % MAIN_MEMORY as u32;
    }

    /// The main memory, for tests and tools.
    pub(crate) fn main_memory(&self) -> &[u8] {
        &*self.main
    }

    /// The line, and whether the automatic reading of the pads runs.
    #[cfg(test)]
    pub(crate) fn line_and_pads(&mut self) -> (u16, bool) {
        self.sync();
        (self.line.number, self.pads_busy)
    }

    /// Mutable access to main memory.
    pub(crate) fn main_memory_mut(&mut self) -> &mut [u8] {
        &mut *self.main
    }

    #[cfg(test)]
    fn places_vec(&self) -> Vec<Place> {
        self.pages.iter().map(|&entry| Place::decode(entry)).collect()
    }

    #[cfg(test)]
    fn place_at(&self, page: usize) -> Place {
        Place::decode(self.pages[page])
    }
}

impl snes_65816::Bus for Bus {
    #[inline(always)]
    fn read(&mut self, address: u32) -> u8 {
        let entry = self.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)];
        self.begin(clocks_from(entry, address));
        self.open_bus = self.load_entry(entry, address);
        self.open_bus
    }

    /// When nothing is due before the second cycle, nothing can change its byte or be seen in between.
    #[inline(always)]
    fn read_program(&mut self, low: u32, high: u32) -> u16 {
        let offset = low & OFFSET;
        let entry = self.pages[(low >> PAGE_BITS) as usize & (PAGES - 1)];
        let clocks = clocks_from(entry, low);
        // Both are in the same page, as a bank ends where a page does.
        if offset != OFFSET && self.clock + clocks < self.next {
            let word = match entry & KIND_MASK {
                KIND_MAIN => {
                    let at = ((entry & START_MASK) | offset) as usize;
                    Some([self.main[at], self.main[at + 1]])
                }
                KIND_ROM => Some(self.cartridge.rom_word_fast((entry & START_MASK) | offset)),
                // Only a write or an event could change this, and there is none.
                KIND_CHIP_ROM if self.chip_left.rom => {
                    Some(self.cartridge.rom_word_fast((entry & START_MASK) | offset))
                }
                KIND_ROM_PARTIAL => self.cartridge.rom_word((entry & START_MASK) | offset),
                _ => None,
            };
            if let Some(word) = word {
                self.clock += clocks * 2;
                self.cycles += 2;
                self.open_bus = word[1];
                return u16::from_le_bytes(word);
            }
        }
        u16::from_le_bytes([self.read(low), self.read(high)])
    }

    fn read_vector(&mut self, address: u32) -> u8 {
        let entry = self.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)];
        self.begin(clocks_from(entry, address));
        let replaced = self.chip.as_mut().and_then(|chip| {
            let (rom, ram) = self.cartridge.memories();
            chip.vector(address, self.clock, rom, ram)
        });
        self.look_at_chip();
        self.open_bus = replaced.unwrap_or_else(|| self.load(address));
        self.open_bus
    }

    #[inline(always)]
    fn write(&mut self, address: u32, value: u8) {
        let entry = self.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)];
        self.begin(clocks_from(entry, address));
        self.open_bus = value;
        self.store_entry(entry, address, value);
    }

    #[inline(always)]
    fn idle(&mut self) {
        self.begin(6);
    }

    #[inline(always)]
    fn interrupts(&mut self) -> Interrupts {
        self.sync();
        Interrupts { nmi: self.nmi_latch, irq: self.irq_flag || self.chip_irq }
    }

    fn acknowledge_nmi(&mut self) {
        self.nmi_latch = false;
    }
}

#[cfg(test)]
mod tests;
