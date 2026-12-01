//! All of the chip: which register belongs to what, and the decompression's registers.
//!
//! fullsnes' "SPC7110 Decompression I/O Ports" and Dark Force's document have those. **neviksti
//! measured** (2008-06-20) that each read of bank $50 is like one of $4800, that each lowers the
//! counter, and that the counter does not stop anything and wraps. The registers in the list are also
//! the only ones in that area, and the others are open bus.

use forge_state::{StateIo, Stateful};

use crate::decompress::{Decompressor, Missing};
use crate::map::{Place, data_address, data_byte, mirror, place};
use crate::math::Math;
use crate::port::Port;
use crate::rtc::{BATTERY, Rate, Rtc4513};

/// $480C: there is data.
const READY: u8 = 0x80;
/// $480B: the directory's mode also says how often the bytes to skip are skipped.
const SCALED: u8 = 0x02;

/// All of an SPC7110's state, and its clock's if the cartridge has one, without the ROM and the RAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spc7110 {
    /// $4801-$480B. The bytes at 8 and 9 are the counter.
    registers: [u8; 11],
    ready: bool,
    decompressor: Decompressor,
    port: Port,
    math: Math,
    /// $4830 and $4834.
    ram_control: u8,
    unknown: u8,
    /// $4831-$4833.
    banks: [u8; 3],
    /// $4840.
    select: u8,
    rtc: Option<Rtc4513>,
}

impl Spc7110 {
    /// The chip as it is turned on, in a cartridge without a clock.
    #[must_use]
    pub fn new() -> Self {
        Self {
            registers: [0; 11],
            ready: false,
            decompressor: Decompressor::default(),
            port: Port::default(),
            math: Math::default(),
            ram_control: 0,
            unknown: 0,
            banks: [0, 1, 2],
            select: 0,
            rtc: None,
        }
    }

    /// The same in a cartridge with an RTC-4513. It shows `time` at master clock 0, as
    /// [`Rtc4513::new`] says.
    #[must_use]
    pub fn with_rtc(time: u64, rate: Rate) -> Self {
        Self { rtc: Some(Rtc4513::new(time, rate)), ..Self::new() }
    }

    /// The reset button. **A guess:** the chip is as it was turned on. Its clock has a battery, and
    /// goes on, but it is no longer selected. What [`Spc7110::missing`] counts also stays.
    pub fn reset(&mut self, clock: u64) {
        let mut rtc = self.rtc.take();
        if let Some(rtc) = &mut rtc {
            rtc.select(0, clock);
        }
        let missing = self.decompressor.missing;
        *self = Self { rtc, ..Self::new() };
        self.decompressor.missing = missing;
    }

    /// The clock, if the cartridge has one.
    #[must_use]
    pub const fn rtc(&self) -> Option<&Rtc4513> {
        self.rtc.as_ref()
    }

    /// Says what time it is for the player ([`Rtc4513::set_time`]). It does nothing without a clock.
    pub fn set_time(&mut self, time: u64, clock: u64) {
        if let Some(rtc) = &mut self.rtc {
            rtc.set_time(time, clock);
        }
    }

    /// What the clock's battery keeps, besides the cartridge's RAM ([`Rtc4513::battery`]).
    #[must_use]
    pub fn battery(&mut self, clock: u64) -> Option<[u8; BATTERY]> {
        self.rtc.as_mut().map(|rtc| rtc.battery(clock))
    }

    /// Puts that back ([`Rtc4513::load_battery`]). Returns false, and changes nothing, if it is no such data or
    /// there is no clock.
    pub fn load_battery(&mut self, saved: &[u8], time: u64, clock: u64) -> bool {
        self.rtc.as_mut().is_some_and(|rtc| rtc.load_battery(saved, time, clock))
    }

    /// Runs the clock up to a time. It does not have to be called: each access does it.
    pub fn run_to(&mut self, clock: u64) {
        if let Some(rtc) = &mut self.rtc {
            rtc.run_to(clock);
        }
    }

    /// Whether a chip that was loaded can be like this at a time. It was saved at that time, after
    /// [`Spc7110::run_to`].
    #[must_use]
    pub fn fits(&self, clock: u64) -> bool {
        self.rtc.as_ref().is_none_or(|rtc| rtc.clock() == clock)
    }

    /// How often a game used a mode of the decompression that does not exist. Its bytes were 0.
    #[must_use]
    pub const fn missing(&self) -> Missing {
        self.decompressor.missing
    }

    /// What an address of the main processor has. It depends on $4831-$4833.
    #[must_use]
    pub fn place(&self, address: u32) -> Place {
        place(address & 0xFF_FFFF, self.banks)
    }

    /// What $4831-$4833 have. No other register changes [`Spc7110::place`].
    #[must_use]
    pub fn banks(&self) -> [u8; 3] {
        self.banks
    }

    /// Whether $4830 lets the RAM be used.
    #[must_use]
    pub fn has_ram(&self) -> bool {
        self.ram_control & 0x80 != 0
    }

    /// Where an address is in a ROM file of a size, if it is ROM. This is the quick way for a core that
    /// has the ROM itself.
    #[must_use]
    pub fn rom_address(&self, address: u32, size: usize) -> Option<usize> {
        match self.place(address) {
            Place::Program(at) => mirror(at, size.min(crate::PROGRAM)),
            Place::Data(at) => data_address(at, size),
            _ => None,
        }
    }

    /// Where an address is in a RAM of a size, if it is RAM. `None` is also given while $4830 turns the
    /// RAM off.
    #[must_use]
    pub fn ram_address(&self, address: u32, size: usize) -> Option<usize> {
        match self.place(address) {
            Place::Ram(at) if self.has_ram() => mirror(at, size),
            _ => None,
        }
    }

    /// What the main processor, or a DMA, reads at an address, or `None` if it is open bus. **It can
    /// change the chip,** so each byte is read once.
    pub fn read(&mut self, address: u32, clock: u64, rom: &[u8], ram: &[u8]) -> Option<u8> {
        match self.place(address) {
            Place::Registers => Some(self.read_register(address & 0xFF, clock, rom)),
            Place::Decompressed => Some(self.next_byte(rom)),
            Place::Program(_) | Place::Data(_) => {
                self.rom_address(address, rom.len()).map(|at| rom[at])
            }
            Place::Ram(_) => self.ram_address(address, ram.len()).map(|at| ram[at]),
            Place::Nothing => None,
        }
    }

    /// Writes a byte to a register or to the RAM. Anything else is ignored.
    pub fn write(&mut self, address: u32, value: u8, clock: u64, rom: &[u8], ram: &mut [u8]) {
        match self.place(address) {
            Place::Registers => self.write_register(address & 0xFF, value, clock, rom),
            Place::Ram(_) => {
                if let Some(at) = self.ram_address(address, ram.len()) {
                    ram[at] = value;
                }
            }
            _ => {}
        }
    }

    fn read_register(&mut self, register: u32, clock: u64, rom: &[u8]) -> u8 {
        match register {
            0x00 => self.next_byte(rom),
            0x01..=0x0B => self.registers[register as usize - 1],
            // Reading it clears it ("cleared after successful read").
            0x0C => u8::from(std::mem::take(&mut self.ready)) * READY,
            0x10..=0x1A => self.port.read(register - 0x10, rom),
            0x20..=0x2F => self.math.read(register - 0x20),
            0x30 => self.ram_control,
            0x31..=0x33 => self.banks[register as usize - 0x31],
            0x34 => self.unknown,
            0x40 => self.select,
            0x41 => self.rtc.as_mut().map_or(0, |rtc| rtc.read(clock)),
            // $4842: it is always ready, also without a clock (a guess).
            _ => READY,
        }
    }

    fn write_register(&mut self, register: u32, value: u8, clock: u64, rom: &[u8]) {
        match register {
            0x01..=0x0B => {
                self.registers[register as usize - 1] = value;
                if register == 0x06 {
                    self.start(rom);
                }
            }
            0x10..=0x1A => self.port.write(register - 0x10, value),
            0x20..=0x2F => self.math.write(register - 0x20, value),
            0x30 => self.ram_control = value,
            0x31..=0x33 => self.banks[register as usize - 0x31] = value,
            0x34 => self.unknown = value,
            0x40 => {
                self.select = value;
                if let Some(rtc) = &mut self.rtc {
                    rtc.select(value, clock);
                }
            }
            0x41 => {
                if let Some(rtc) = &mut self.rtc {
                    rtc.write(value, clock);
                }
            }
            _ => {}
        }
    }

    /// $4806 was written. The directory has four bytes for each entry: the mode, and where the
    /// data is, with the highest byte first.
    ///
    /// **Guesses:** the data is there at once. The bytes to skip ($4805-$4806) are skipped without the
    /// counter. fullsnes finds it "more or less reasonable" that they are skipped, and has nothing
    /// on how the mode changes their number. If $480B has bit 1, they are skipped 2 times as often in
    /// mode 1 and 4 times in mode 2. The Super Famicom Development Wiki's version of Dark Force's
    /// document has that, with question marks for both.
    fn start(&mut self, rom: &[u8]) {
        let [low, middle, high, index, skip_low, skip_high, _, _, _, _, control] = self.registers;
        let directory = u32::from_le_bytes([low, middle, high, 0]);
        let entry = directory + u32::from(index) * 4;
        let byte = |at| data_byte((entry + at) & 0xFF_FFFF, rom);
        let mode = byte(0);
        let data = u32::from_be_bytes([0, byte(1), byte(2), byte(3)]);
        self.decompressor.start(mode, data, rom);
        let times = if control & SCALED != 0 { 1 << mode.min(2) } else { 1 };
        for _ in 0..u32::from(u16::from_le_bytes([skip_low, skip_high])) * times {
            self.decompressor.byte(rom);
        }
        self.ready = true;
    }

    /// $4800, or any address in bank $50.
    fn next_byte(&mut self, rom: &[u8]) -> u8 {
        let counter = u16::from_le_bytes([self.registers[8], self.registers[9]]).wrapping_sub(1);
        [self.registers[8], self.registers[9]] = counter.to_le_bytes();
        self.decompressor.byte(rom)
    }
}

impl Default for Spc7110 {
    fn default() -> Self {
        Self::new()
    }
}

impl Stateful for Spc7110 {
    /// All of it, as the section `7110`, and the clock as `4513` if there is one. The state goes into a
    /// chip that was made with a clock or without one as it was. Otherwise it fails.
    fn state(&mut self, io: &mut StateIo) {
        let Self {
            registers,
            ready,
            decompressor,
            port,
            math,
            ram_control,
            unknown,
            banks,
            select,
            rtc,
        } = self;
        let mut has_rtc = rtc.is_some();
        io.section(*b"7110", 1, |io, _| {
            registers.state(io);
            ready.state(io);
            decompressor.state(io);
            port.state(io);
            math.state(io);
            ram_control.state(io);
            unknown.state(io);
            banks.state(io);
            select.state(io);
            has_rtc.state(io);
        });
        if has_rtc != rtc.is_some() {
            io.fail("the state is of a cartridge with another clock");
        } else if let Some(rtc) = rtc {
            io.section(*b"4513", 1, |io, _| rtc.state(io));
        }
    }
}
