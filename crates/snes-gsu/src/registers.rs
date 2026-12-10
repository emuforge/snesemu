//! What the main processor reads and writes.
//!
//! (fullsnes, "GSU-n I/O Map", "GSU-n General I/O Ports" and "GSU-n Bitmap I/O Ports".)

use crate::execute::NOP;
use crate::{Gsu, Model};

/// What an address is, after mirrors.
#[derive(Clone, Copy)]
enum Port {
    /// A byte of R0 to R15.
    Register(u8),
    /// SFR and the others, $30 to $3F.
    Control(u8),
    /// MC1 has SFR instead of all others that can be read, but VCR. This is SFR's low or
    /// high byte at an address where nothing can be written.
    Status(u8),
    Cache(u16),
    Nothing,
}

impl Model {
    /// What an address in the registers' area is. Only its lower 16 bits count.
    fn port(self, address: u32) -> Port {
        let low = address as u16;
        let small = low as u8 & 0x3f;
        match (self, low) {
            (_, 0x3100..0x3300) => Port::Cache(low - 0x3100),
            (Self::Mario, 0x3000..0x3480) if low & 0x80 == 0 => match low & 0x7f {
                0x00..=0x1f if low < 0x3100 => Port::Register(small),
                0x40..=0x5f => Port::Register(small),
                0x30..=0x3f | 0x70..=0x7f => Port::Control(small),
                // $3060-306F and its mirrors read as SFR. **A guess:** writes do nothing.
                0x60..=0x6f => Port::Status(small),
                _ => Port::Nothing,
            },
            (Self::Gsu1 | Self::Gsu2, 0x3000..0x3500) => match small {
                0x00..=0x1f => Port::Register(small),
                // $3020-302F are $3030-303F too.
                _ => Port::Control(small | 0x10),
            },
            _ => Port::Nothing,
        }
    }

    /// VCR. fullsnes has MC1's (as a blob) and the GSU-2's. [`Model::Gsu1`]'s is a guess.
    const fn version(self) -> u8 {
        match self {
            Self::Mario => 1,
            Self::Gsu1 => 2,
            Self::Gsu2 => 4,
        }
    }
}

impl Gsu {
    /// The main processor reads a register, at a time that is not before the last one. `None`
    /// is open bus. Only the lower 16 bits of the address count: [`Model::place`] says which
    /// banks have them.
    ///
    /// While it runs, only SFR, SCMR and VCR may be used, and SCMR can only be written.
    /// **A guess:** all others read as 0 then. On MC1, SFR's mirrors can still be read.
    pub fn read(&mut self, address: u32, clock: u64, rom: &[u8], ram: &mut [u8]) -> Option<u8> {
        self.run_to(clock, rom, ram);
        let value = match (self.model, self.model.port(address)) {
            (_, Port::Nothing) => return None,
            (_, Port::Control(0x3b)) => self.model.version(),
            (_, Port::Control(port @ 0x30..=0x31) | Port::Status(port))
            | (Model::Mario, Port::Control(port)) => self.read_status(port, clock),
            _ if self.running => 0,
            (_, Port::Register(port)) => {
                self.r[port as usize >> 1].to_le_bytes()[port as usize & 1]
            }
            (_, Port::Cache(index)) => self.cache[index as usize & 0x1ff],
            (_, Port::Control(port)) => match port {
                0x34 => self.pbr,
                0x36 => self.rombr,
                0x3c => self.rambr,
                0x3e => self.cbr as u8,
                0x3f => (self.cbr >> 8) as u8,
                _ => 0,
            },
        };
        Some(value)
    }

    /// A byte of SFR. A read of the high byte clears the interrupt flag. fullsnes says "reset
    /// on read". **Guesses:** only the byte that has it counts. IL and IH are always 0:
    /// fullsnes only supposes that they are set and cleared within an instruction.
    fn read_status(&mut self, port: u8, clock: u64) -> u8 {
        if port & 1 == 0 {
            let reads = self.running && self.rom_waiting || self.rom_ready > clock;
            self.flags() | u8::from(self.running) << 5 | u8::from(reads) << 6
        } else {
            let irq = std::mem::take(&mut self.irq);
            self.prefix.alt | u8::from(self.prefix.with) << 4 | u8::from(irq) << 7
        }
    }

    /// Z, CY, S and OV, as SFR's low byte has them.
    #[inline]
    pub(crate) fn flags(&self) -> u8 {
        u8::from(self.zero) << 1
            | u8::from(self.carry) << 2
            | u8::from(self.sign) << 3
            | u8::from(self.overflow) << 4
    }

    /// Whether an address is SFR's low byte (`Some(0)`) or high byte (`Some(1)`).
    #[inline]
    pub fn status_byte(&self, address: u32) -> Option<u8> {
        match self.model.port(address) {
            Port::Control(0x30) => Some(0),
            Port::Control(0x31) => Some(1),
            _ => None,
        }
    }

    /// Whether the raw IRQ flag in SFR's high byte is set (even if masked in CFGR).
    #[inline]
    pub const fn irq_flag(&self) -> bool {
        self.irq
    }

    /// The main processor writes to a register, at a time that is not before the last one. Only
    /// the lower 16 bits of the address count: [`Model::place`] says which banks have them.
    ///
    /// **A guess:** while it runs, all writes but those to SFR and SCMR are ignored.
    pub fn write(&mut self, address: u32, value: u8, clock: u64, rom: &[u8], ram: &mut [u8]) {
        self.run_to(clock, rom, ram);
        match self.model.port(address) {
            Port::Control(0x30) => self.write_status(value, clock),
            Port::Control(0x3a) => self.write_screen_mode(value, clock),
            _ if self.running => {}
            Port::Register(port) if port & 1 == 0 => self.latch = value,
            Port::Register(port) => {
                self.r[port as usize >> 1] = u16::from_le_bytes([self.latch, value]);
                match port {
                    // fullsnes does not know if this makes the ROM buffer read. **A guess:** it
                    // does, when the GSU runs.
                    0x1d => {
                        self.rom_address = u32::from(self.rombr) << 16 | u32::from(self.r[14]);
                        self.rom_waiting = true;
                    }
                    0x1f => self.start(clock),
                    _ => {}
                }
            }
            Port::Cache(index) => {
                self.cache[index as usize & 0x1ff] = value;
                // A line counts as loaded when its last byte is written.
                if index & 0xf == 0xf {
                    self.lines |= 1 << (index >> 4);
                }
            }
            Port::Control(0x34) => self.pbr = value,
            Port::Control(0x37) => self.cfgr = value,
            Port::Control(0x38) => self.scbr = value,
            Port::Control(0x39) => self.clsr = value,
            Port::Control(_) | Port::Status(_) | Port::Nothing => {}
        }
    }

    /// SFR's low byte: the flags, and GO. Without GO, the GSU stops, the cache is empty, and
    /// CBR is 0, also when the GSU did not run. GO starts it where R15 is.
    ///
    /// **A guess:** GO on a GSU that runs changes only the flags.
    fn write_status(&mut self, value: u8, clock: u64) {
        self.zero = value & 0x02 != 0;
        self.carry = value & 0x04 != 0;
        self.sign = value & 0x08 != 0;
        self.overflow = value & 0x10 != 0;
        if value & 0x20 == 0 {
            self.halt();
            self.empty_cache(0);
        } else if !self.running {
            self.start(clock);
        }
    }

    /// Sets GO. **A guess:** there is nothing to run yet. So a NOP is run while the
    /// first byte is fetched.
    fn start(&mut self, clock: u64) {
        self.clock = clock;
        self.running = true;
        self.pipe = NOP;
        self.start_rom_buffer(clock);
    }

    /// SCMR. Its RON and RAN can change while the GSU runs. **A guess:** all the other bits
    /// change too, and count at once.
    fn write_screen_mode(&mut self, value: u8, clock: u64) {
        self.scmr = value;
        if !self.ron() && self.rom_ready > clock {
            // **A guess:** what the ROM buffer was reading is read again later.
            self.rom_waiting = true;
        } else if self.running {
            self.start_rom_buffer(clock);
        }
    }

    /// Lets the ROM buffer read if it was waiting for the ROM.
    fn start_rom_buffer(&mut self, clock: u64) {
        if self.rom_waiting && self.ron() {
            self.rom_waiting = false;
            self.rom_ready = clock.max(self.clock) + self.pace().rom_buffer();
        }
    }
}
