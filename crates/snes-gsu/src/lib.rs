//! The Super FX: the GSU, a processor in cartridges that draws.
//!
//! [`Gsu`] is the MARIO chip, the GSU-1 or the GSU-2 ([`Model`]). It runs the game's own
//! program, and needs no firmware. It has no ROM or RAM: they are lent to each call.
//!
//! ```
//! use snes_gsu::{Gsu, Model};
//!
//! // IWT R1,#$1234, STOP, and a NOP, as STOP always fetches one more byte.
//! let mut rom = vec![1; 0x8000];
//! rom[..5].copy_from_slice(&[0xf1, 0x34, 0x12, 0x00, 0x01]);
//! let mut ram = vec![0; 0x8000];
//!
//! let mut gsu = Gsu::new(Model::Gsu2);
//! gsu.write(0x303a, 0x18, 0, &rom, &mut ram); // It gets the ROM and the RAM.
//! gsu.write(0x301e, 0x00, 0, &rom, &mut ram);
//! gsu.write(0x301f, 0x80, 0, &rom, &mut ram); // It starts at $8000.
//! assert!(gsu.running() && gsu.has_rom() && gsu.has_ram());
//!
//! while let Some(time) = gsu.next_event() {
//!     gsu.run_to(time, &rom, &mut ram);
//! }
//! assert!(gsu.irq() && !gsu.running());
//! assert_eq!(gsu.read(0x3002, 1000, &rom, &mut ram), Some(0x34));
//! ```
//!
//! # Time
//!
//! Times are in the console's master clocks since power-on. A cycle is 1 of them at
//! 21.4 MHz, and 2 at 10.7 MHz. **That is a simplification:** the chip has its own crystal
//! with 21.44 MHz (fullsnes, "Pinouts GSU Chips"), so on a console its cycles drift against
//! the console's, and this is about 0.2% fast on NTSC consoles and 0.7% slow on PAL ones.
//!
//! [`Gsu::run_to`] does everything that happens up to a time. **An instruction counts as
//! done when it starts,** except for STOP, which clears GO and asks for an interrupt exactly
//! when it ends. So what an instruction does to registers and RAM can be there early, by at
//! most the time that this instruction takes: [`LONGEST`]. An instruction only starts before the
//! time that was asked for, and STOP can end exactly then. So any pieces give the same state as
//! one call. While the GSU is stopped, time passes without any work.
//!
//! # What the core has to do
//!
//! - **Where things are:** [`Model::place`] says what an address of the main processor has.
//!   ROM and RAM repeat as [`mirror`] says. Registers go to [`Gsu::read`] and [`Gsu::write`],
//!   which run the GSU up to that time first. `None` is open bus.
//! - **When the GSU has the ROM** ([`Gsu::has_rom`]: it runs, and RON is set), the main processor
//!   reads [`vector`] at all ROM addresses. **When it has the RAM** ([`Gsu::has_ram`]),
//!   the main processor's writes are ignored and its reads are open bus. That is a
//!   guess, as no document that this rests on says what happens. While either is true, call
//!   [`Gsu::run_to`] before each access to that memory, as STOP gives both back. **With [`Ahead`], it
//!   has calls of its own for all of this.**
//! - **The interrupt** is a level, [`Gsu::irq`]. [`Gsu::next_event`] gives the first time at
//!   which it can go up by itself. That is exact when STOP is running. Otherwise it is only a
//!   few clocks ahead, as any instruction can be followed by STOP. [`Ahead`] looks much
//!   further. `None` means that it stays as it is until the next read or write of a register.
//!   That includes a GSU that waits for a bus that SCMR took from it, and an interrupt that is
//!   off in CFGR: then the GSU can be left alone.
//! - **Call [`Gsu::next_event`] again after each read, write, reset and loaded state.**
//! - **Savestates:** [`Gsu`] is forge's `Stateful`. [`Gsu::run_to`] comes before saving, and
//!   [`Gsu::fits`] says whether one that was loaded can be at that time.
//!
//! # What it rests on
//!
//! - **fullsnes** by Martin Korth (nocash), <https://problemkaputt.de/fullsnes.htm>: all
//!   sections named "SNES Cart GSU-n", and "SNES Pinouts GSU Chips". Comments name the section.
//!   Parts of it quote a book that this does not use.
//!
//! The SNESdev Wiki's page (<https://snes.nesdev.org/wiki/Super_FX>) only has an overview.
//! **Where fullsnes says nothing, says "unknown" or contradicts itself, the comment says that
//! it is a guess.** All timing beyond its instruction tables is in `timing.rs`, with
//! how it was derived.
//!
//! **Not emulated:** MC1's STOP that hangs shortly after a write to RAM, and the garbage that GETB
//! reads when CACHE follows a change of R14 closely. fullsnes says that they exist, and
//! not exactly when or what happens. No known cartridge has backup RAM, so BRAMR does nothing.
#![forbid(unsafe_code)]

mod ahead;
mod execute;
mod fetch;
mod map;
mod memory;
mod pixels;
mod registers;
mod state;
#[cfg(test)]
mod tests;
mod timing;

pub use ahead::Ahead;
pub use map::{Place, mirror, vector};
pub use timing::LONGEST;

use memory::Memory;
use timing::Pace;

/// Which chip it is. A cartridge's header does not say it (fullsnes, "GSU-n Memory Map").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// The MARIO chip, MC1.
    Mario,
    /// GSU-1. fullsnes does not have its registers' mirrors or its version code. **A
    /// guess:** the mirrors are the GSU-2's, and the version is 2.
    Gsu1,
    /// GSU-2.
    Gsu2,
}

/// What the prefixes have chosen for the next instruction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Prefix {
    /// Sreg.
    source: u8,
    /// Dreg.
    target: u8,
    /// ALT1 is bit 0, and ALT2 is bit 1.
    alt: u8,
    /// The B flag, which WITH sets.
    with: bool,
}

/// All of a GSU's state, without the ROM and the RAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gsu {
    model: Model,
    /// When the next instruction starts, or when STOP ends. It means nothing while the GSU
    /// is stopped.
    clock: u64,
    /// GO.
    running: bool,
    /// STOP was run, and ends at `clock`.
    stopping: bool,
    /// R15 is the address after `pipe` while an instruction runs, and between instructions it
    /// is the address of the byte that is fetched next.
    r: [u16; 16],
    /// What was last written to the low byte of a register.
    latch: u8,
    /// The byte that was fetched and is run next.
    pipe: u8,
    prefix: Prefix,
    zero: bool,
    carry: bool,
    sign: bool,
    overflow: bool,
    /// The flag in SFR, also when CFGR keeps it from the main processor.
    irq: bool,
    pbr: u8,
    rombr: u8,
    /// 1 bit.
    rambr: u8,
    cfgr: u8,
    scbr: u8,
    clsr: u8,
    scmr: u8,
    colr: u8,
    por: u8,

    /// What the ROM buffer has, or is reading: ROMBR and R14 as they were when R14 changed. The
    /// ROM never changes, so its byte is only read when it is used.
    rom_address: u32,
    /// When the ROM buffer has its byte.
    rom_ready: u64,
    /// The ROM buffer cannot read yet, as the GSU does not have the ROM.
    rom_waiting: bool,
    /// The last address in RAM, for SBK.
    ram_address: u16,
    /// When the RAM buffer has been written. The RAM has the data before that.
    store_ready: u64,

    /// The first pixel cache. The leftmost pixel is the lowest byte.
    pixels: u64,
    /// Which pixels were drawn, with the leftmost in bit 7, as in a tile.
    drawn: u8,
    /// Where these pixels are: Y, and then X without its lowest 3 bits.
    pixels_at: u16,
    /// When the second pixel cache has been written. The RAM has its data before that.
    pixels_ready: u64,

    cbr: u16,
    /// Which lines of the code cache are loaded, one bit each.
    lines: u32,
    /// How many bytes were loaded of a line that is still being loaded. 0 is none.
    filled: u8,
    /// The address of that line.
    filling: u16,
    cache: [u8; 0x200],
    /// Optional clock speed multiplier in percent (`100` = stock hardware). Not saved.
    speed_percent: u32,
}

impl Gsu {
    /// A GSU at power-on.
    ///
    /// fullsnes has R1 and R2 as 0 on reset ("GSU-n I/O Map"). **A guess:** so is
    /// everything else.
    pub const fn new(model: Model) -> Self {
        Self {
            model,
            clock: 0,
            running: false,
            stopping: false,
            r: [0; 16],
            latch: 0,
            pipe: execute::NOP,
            prefix: Prefix { source: 0, target: 0, alt: 0, with: false },
            zero: false,
            carry: false,
            sign: false,
            overflow: false,
            irq: false,
            pbr: 0,
            rombr: 0,
            rambr: 0,
            cfgr: 0,
            scbr: 0,
            clsr: 0,
            scmr: 0,
            colr: 0,
            por: 0,
            rom_address: 0,
            rom_ready: 0,
            rom_waiting: false,
            ram_address: 0,
            store_ready: 0,
            pixels: 0,
            drawn: 0,
            pixels_at: 0,
            pixels_ready: 0,
            cbr: 0,
            lines: 0,
            filled: 0,
            filling: 0,
            cache: [0; 0x200],
            speed_percent: 100,
        }
    }

    /// Sets the Super FX clock speed multiplier in percent (`100` = stock hardware, `100..=400`).
    pub fn set_speed_percent(&mut self, percent: u32) {
        self.speed_percent = percent.clamp(100, 400);
    }

    /// Resets it at a time. **A guess:** all of its state is as at power-on.
    pub fn reset(&mut self, clock: u64) {
        *self = Self { clock, speed_percent: self.speed_percent, ..Self::new(self.model) };
    }

    /// Runs it up to a time ([how exactly](crate#time)). A time that is already past
    /// changes nothing.
    #[inline]
    pub fn run_to(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        if self.running && self.clock <= clock {
            self.run(clock, &mut Memory::new(rom, ram, self.pace(), ()));
            self.end_stop(clock);
        }
    }

    /// Whether GO is set.
    pub const fn running(&self) -> bool {
        self.running
    }

    /// Whether it has the ROM: the main processor reads [`vector`] instead.
    ///
    /// (fullsnes, "GSU-n Memory Map", "GSU Interrupt Vectors".)
    pub const fn has_rom(&self) -> bool {
        self.running && self.ron()
    }

    /// Whether it has the RAM. [What the main processor sees then](crate#what-the-core-has-to-do)
    /// is a guess, and so is that it depends on GO, as for the ROM.
    pub const fn has_ram(&self) -> bool {
        self.running && self.ran()
    }

    /// Whether it asks for an interrupt: STOP was run, CFGR does not forbid it, and SFR's
    /// high byte was not read since.
    ///
    /// **A guess:** a change of CFGR works on an interrupt that is already there.
    pub const fn irq(&self) -> bool {
        self.irq && !self.masked()
    }

    /// The first time at which [`Gsu::irq`] can change by itself. It can be too early, and never
    /// too late. When STOP is running, it is exact. `None` is never.
    ///
    /// Without [`Ahead`], it is the least time for what was fetched already and then a STOP: 1
    /// to 4 cycles. It costs about as much as comparing a few numbers, or looking at the next
    /// instruction when SCMR keeps a bus from the GSU.
    pub fn next_event(&self) -> Option<u64> {
        if !self.running || self.irq || self.masked() {
            return None;
        }
        if self.stopping {
            return Some(self.clock);
        }
        if !(self.ron() && self.ran()) && self.blocked() {
            return None;
        }
        let cycle = self.pace().cycle;
        Some(match self.pipe {
            execute::STOP => self.clock + cycle,
            // A byte for each operand, and then one for STOP.
            opcode => self.clock + cycle * (2 + u64::from(execute::operands(opcode))),
        })
    }

    /// RON and RAN give it the buses, and CFGR can keep its interrupt from the main processor
    /// (fullsnes, "GSU-n Bitmap I/O Ports" and "GSU-n General I/O Ports").
    const fn ron(&self) -> bool {
        self.scmr & 0x10 != 0
    }

    const fn ran(&self) -> bool {
        self.scmr & 0x08 != 0
    }

    const fn masked(&self) -> bool {
        self.cfgr & 0x80 != 0
    }

    const fn pace(&self) -> Pace {
        let base = Pace::new(self.clsr & 1 != 0);
        if self.speed_percent <= 100 {
            return base;
        }
        let scale = self.speed_percent as u64;
        let cycle = (base.cycle * 100) / scale;
        let access = (base.access * 100) / scale;
        Pace {
            cycle: if cycle == 0 { 1 } else { cycle },
            access: if access == 0 { 1 } else { access },
        }
    }
}
