//! What the main processor reads and writes.

use crate::bus::{Cartridge, Place, Work, ram_byte, repeated, rom_byte};
use crate::cpu::PAGE;
use crate::{Cx4, timing};

/// The bits of the status, which is read at $7F53 (ikari_01, "Registers").
pub mod status {
    /// An interrupt waits. $7F5E clears this.
    pub const IRQ: u8 = 0x02;
    /// The chip is suspended.
    pub const SUSPENDED: u8 = 0x01;
    /// The program, a load or a DMA runs (nocash and ikari_01, 2016-08-14).
    pub const BUSY: u8 = 0x40;
    /// The chip has the cartridge.
    pub const CARTRIDGE: u8 = 0x80;
}

/// The bits that $7F40 to $7F52 keep. The others read as 0 (ikari_01, 2016-08-14). Which are used
/// is from ikari_01's "Registers", and the page has 15 bits as P does.
const KEPT: [u8; 0x13] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0xFF, 0xFF, 0xFF, 0x03, 0xFF, 0x7F, 0xFF,
    0x77, 0x01, 0x01,
];

/// The registers that the main processor writes and the chip uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ports {
    /// $7F40 to $7F52.
    pub registers: [u8; 0x13],
    /// $7F60 to $7F7F.
    pub vectors: [u8; 0x20],
}

impl Default for Ports {
    /// The values at power-on (see the crate's guesses).
    fn default() -> Self {
        let mut registers = [0; 0x13];
        registers[0x10] = 0x33;
        registers[0x12] = 0x01;
        Self { registers, vectors: [0; 0x20] }
    }
}

impl Ports {
    /// Whether they have only bits that they keep.
    pub(crate) fn is_sane(&self) -> bool {
        self.registers.iter().zip(KEPT).all(|(value, kept)| value & !kept == 0)
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.registers[at], self.registers[at + 1]])
    }

    fn long(&self, at: usize) -> u32 {
        u32::from(self.word(at)) | u32::from(self.registers[at + 2]) << 16
    }

    pub(crate) fn base(&self) -> u32 {
        self.long(0x9)
    }

    fn page(&self) -> u16 {
        self.word(0xD) & PAGE
    }

    pub(crate) fn start(&self) -> (u16, u8) {
        (self.page(), self.registers[0xF])
    }

    pub(crate) fn locked(&self, half: u8) -> bool {
        self.registers[0xC] >> (half & 1) & 1 != 0
    }

    pub(crate) fn rom_wait(&self) -> u8 {
        self.registers[0x10] >> 4 & 7
    }

    pub(crate) fn ram_wait(&self) -> u8 {
        self.registers[0x10] & 7
    }

    /// The waitstates of an address, if it is on the cartridge's bus.
    pub(crate) fn waitstates(&self, address: u32) -> Option<u8> {
        match Place::of(address) {
            Place::Rom(_) => Some(self.rom_wait()),
            Place::Ram(_) => Some(self.ram_wait()),
            Place::Chip(_) | Place::Nothing => None,
        }
    }

    /// The waitstates for loading a page. Where there is nothing, they are those of the ROM, which is
    /// a guess.
    pub(crate) fn load_wait(&self, address: u32) -> u8 {
        self.waitstates(address).unwrap_or(self.rom_wait())
    }

    pub(crate) fn irq_off(&self) -> bool {
        self.registers[0x11] & 1 != 0
    }
}

impl Cx4 {
    /// Where an address is in a ROM of a size, if it is ROM. **Only a chip that [is
    /// quiet](Cx4::is_quiet) gives what is there.**
    #[must_use]
    pub fn rom_address(address: u32, size: usize) -> Option<usize> {
        match Place::of(address) {
            Place::Rom(at) if at < size => Some(at),
            Place::Rom(at) if size != 0 => Some(repeated(at, size)),
            _ => None,
        }
    }

    /// Reads for the main processor, after running up to the time. `None` is open bus.
    pub fn read(&mut self, address: u32, clock: u64, rom: &[u8], ram: &mut [u8]) -> Option<u8> {
        self.run_to(clock, rom, ram);
        self.peek(address, rom, ram)
    }

    /// What [`Cx4::read`] reads, as the chip is now. Reading changes nothing.
    #[must_use]
    pub fn peek(&self, address: u32, rom: &[u8], ram: &[u8]) -> Option<u8> {
        let taken = self.suspension.is_none() && self.has_cartridge();
        match (Place::of(address), address & 0xFFFF) {
            // The chip's ports and vectors take the place of the ROM's (ikari_01, 2016-08-14).
            (Place::Rom(_), low @ 0xFFC0..)
                if address >> 16 & 0xFF == 0 && self.work != Work::Idle =>
            {
                Some(self.port(low as usize - 0xFFC0 + 0x7F40))
            }
            // ikari_01, 2016-08-14.
            (Place::Rom(_) | Place::Ram(_), _) if taken => Some(0),
            (Place::Rom(at), _) => Some(rom_byte(rom, at)),
            (Place::Ram(at), _) => Some(ram_byte(ram, at)),
            (Place::Chip(_), low) => Some(self.port(low as usize)),
            (Place::Nothing, low @ 0x6000..=0x7FFF) if address >> 16 & 0x40 == 0 => {
                Some(self.port(low as usize))
            }
            (Place::Nothing, _) => None,
        }
    }

    /// Writes for the main processor, after running up to the time.
    pub fn write(&mut self, address: u32, value: u8, clock: u64, rom: &[u8], ram: &mut [u8]) {
        self.run_to(clock, rom, ram);
        let low = (address & 0xFFFF) as usize;
        match Place::of(address) {
            Place::Rom(_) => {}
            Place::Ram(at) => {
                if self.suspension.is_some() || !self.has_cartridge() {
                    Cartridge { rom, ram }.set_ram(at, value);
                }
            }
            Place::Chip(at) => {
                if !self.uses_ram() {
                    self.ram[at] = value;
                }
            }
            Place::Nothing if address >> 16 & 0x40 == 0 && (0x7F40..=0x7FFF).contains(&low) => {
                self.set_port(low, value, self.rate.cycle(clock));
            }
            Place::Nothing => {}
        }
    }

    /// The status (ikari_01, "$7f53").
    fn status(&self) -> u8 {
        let bit = |set: bool, bit: u8| if set { bit } else { 0 };
        bit(self.has_cartridge(), status::CARTRIDGE)
            | bit(self.work != Work::Idle, status::BUSY)
            | bit(self.irq_waits, status::IRQ)
            | bit(self.suspension.is_some(), status::SUSPENDED)
    }

    /// Reads $6000 to $7FFF (ikari_01, "Registers" and 2016-08-14).
    fn port(&self, low: usize) -> u8 {
        match low {
            0x6000..=0x7F3F if self.uses_ram() => 0xFF,
            0x6000..=0x6BFF | 0x7000..=0x7BFF => self.ram[low & 0xFFF],
            0x7F40..=0x7F52 => self.ports.registers[low - 0x7F40],
            0x7F58 | 0x7F5A => 0,
            0x7F53..=0x7F5F => self.status(),
            0x7F60..=0x7F7F => self.ports.vectors[low - 0x7F60],
            0x7F80..=0x7FAF | 0x7FC0..=0x7FEF => {
                let (register, byte) = ((low & 0x3F) / 3, (low & 0x3F) % 3);
                let register = if self.runs() { 0 } else { register };
                (self.cpu.r[register] >> (8 * byte)) as u8
            }
            _ => 0,
        }
    }

    /// Writes $7F40 to $7FFF, at a cycle up to which the chip ran (ikari_01, "Registers").
    fn set_port(&mut self, low: usize, value: u8, cycle: u64) {
        if let 0x7F40..=0x7F52 = low {
            let at = low - 0x7F40;
            self.ports.registers[at] = value & KEPT[at];
        }
        let free = self.work == Work::Idle && self.suspension.is_none();
        match low {
            0x7F47 if free => {
                let ports = &self.ports;
                let work =
                    Work::Dma { from: ports.long(0), to: ports.long(5), left: ports.word(3) };
                self.begin(cycle, work);
            }
            0x7F48 if free => {
                let from = self.page_address(self.ports.page());
                let work = self.load_work(value & 1, from, false);
                self.begin(cycle, work);
            }
            0x7F4F if free => self.start(cycle),
            0x7F51 if self.ports.irq_off() => {
                self.irq_line = false;
                self.irq_waits = false;
            }
            0x7F53 => {
                self.work = Work::Idle;
                self.access = None;
            }
            0x7F55 => self.suspend(cycle, u64::MAX),
            0x7F56..=0x7F5C => {
                let length = (low - 0x7F55) as u64 * timing::SUSPEND;
                self.suspend(cycle, cycle.saturating_add(length));
            }
            0x7F5D => self.resume(cycle),
            0x7F5E => self.irq_waits = false,
            0x7F60..=0x7F7F => self.ports.vectors[low - 0x7F60] = value,
            0x7F80..=0x7FAF | 0x7FC0..=0x7FEF if !self.runs() => {
                let (register, byte) = ((low & 0x3F) / 3, (low & 0x3F) % 3);
                let register = &mut self.cpu.r[register];
                *register = *register & !(0xFF << (8 * byte)) | u32::from(value) << (8 * byte);
            }
            _ => {}
        }
    }
}
