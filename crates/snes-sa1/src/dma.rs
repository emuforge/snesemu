//! DMA inside the cartridge: $2230 to $2239. From fullsnes, "SA-1 DMA Transfers".
//!
//! A normal DMA starts with the write of $2236 to I-RAM, or of $2237 to BW-RAM, while DCNT has DMA
//! on. Each byte moves at its own time, at the documented speeds, and at the last one's time CFR's
//! flag is set.
//!
//! **While a DMA from the ROM runs, the SA-1's processor stops.** No document says so, but Jumpin' Derby
//! needs it. It starts DMAs of up to 576 bytes only 332 clocks after each other, and turns DMA off 8 clocks after each
//! start. When the processor runs on, most of its letters are missing. When only turning DMA off changes
//! nothing, some are still broken. Of 50 files with an SA-1, only one other gave another number of pictures, which was one more.
//!
//! These are guesses, as fullsnes does not say:
//!
//! - The processor also stops for a DMA from the ROM to I-RAM. The game only shows it for BW-RAM.
//! - In a DMA between BW-RAM and I-RAM, the SA-1's processor runs on. The priority bit only changes what its
//!   accesses cost (`timing.rs`), and fullsnes says that it is only for these.
//! - SDA, DDA and DTC themselves do not change. A ROM address is translated once, at the
//!   start, and then goes on in the ROM. Others wrap at 18 bits (BW-RAM) and 11 bits (I-RAM).
//! - Write protection does not stop a DMA or a character conversion: it is for the processors.
//! - A length of 0 moves nothing, and sets the flag at once. The reserved source, and the same
//!   memory on both sides, start nothing and set nothing.
//! - Another start ends the running DMA. Turning DMA off in DCNT, or turning character conversion
//!   on, does so too. The running DMA's flag is not set then.

use forge_state::{state_enum, state_struct};

use crate::NEVER;
use crate::chip::Chip;
use crate::convert::{Conversion, Rows};
use crate::map;
use crate::signals::own;
use crate::timing::{DMA_FAST, DMA_SLOW, Uses};

/// Bits of DCNT.
const ON: u8 = 0x80;
const PRIORITY: u8 = 0x40;
const CONVERT: u8 = 0x20;
const AUTOMATIC: u8 = 0x10;
const TO_BW_RAM: u8 = 0x04;
/// The bit of CDMA that ends a conversion of type 1.
const END: u8 = 0x80;

/// One end of a DMA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum End {
    #[default]
    Rom,
    BwRam,
    IRam,
}
state_enum!(End { Rom, BwRam, IRam });

/// A normal DMA that is not done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Transfer {
    source: End,
    destination: End,
    from: u32,
    to: u32,
    /// How many bytes are left, which is never 0.
    left: u16,
    /// When the next byte moves, and how long each one takes.
    next: u64,
    clocks: u64,
    priority: bool,
}
state_struct!(Transfer { source, destination, from, to, left, next, clocks, priority });

impl Transfer {
    /// Whether it can be like this at a time: it was loaded. The next byte is the first one
    /// after that time, and there are at most 65,535 after the first place, which has 24 bits.
    fn is_sane(&self, now: u64) -> bool {
        self.destination != End::Rom
            && self.source != self.destination
            && self.left != 0
            && matches!(self.clocks, DMA_FAST | DMA_SLOW)
            && (now + 1..=now + self.clocks).contains(&self.next)
            && self.from < 0x200_0000
            && self.to < 0x200_0000
    }

    /// When the last byte moves, and the flag is set.
    fn end(&self) -> u64 {
        self.next + u64::from(self.left - 1) * self.clocks
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Dma {
    /// DCNT, and CDMA without its highest bit.
    control: u8,
    pub parameters: u8,
    /// SDA, DDA and DTC.
    source: [u8; 3],
    destination: [u8; 3],
    length: [u8; 2],
    pub transfer: Option<Transfer>,
    /// A conversion of type 1 that was started.
    pub conversion: Option<Conversion>,
    /// What type 2 keeps.
    pub rows: Rows,
}
state_struct!(Dma { control, parameters, source, destination, length, transfer, conversion, rows });

impl Dma {
    /// Until when the processor stops for a DMA, if it does.
    #[inline]
    pub(crate) fn stops_until(&self) -> Option<u64> {
        let transfer = self.transfer.as_ref().filter(|transfer| transfer.source == End::Rom);
        transfer.map(Transfer::end)
    }

    /// Whether it can be like this at a time: it was loaded.
    pub(crate) fn is_sane(&self, now: u64) -> bool {
        self.parameters & END == 0
            && self.transfer.as_ref().is_none_or(|it| it.is_sane(now))
            && self.conversion.as_ref().is_none_or(|it| it.is_sane(now))
            && self.rows.is_sane()
    }

    pub(crate) const POWER_ON: Self = Self {
        control: 0,
        parameters: 0,
        source: [0; 3],
        destination: [0; 3],
        length: [0; 2],
        transfer: None,
        conversion: None,
        rows: Rows::POWER_ON,
    };

    /// The console's reset. Most registers have no documented value, and stay.
    pub(crate) fn reset(&mut self) {
        (self.control, self.parameters) = (0, 0);
        (self.transfer, self.conversion) = (None, None);
        self.rows.start();
    }

    /// When CFR's flag will be set.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.transfer.as_ref().map_or(NEVER, Transfer::end)
    }

    /// Whether a normal DMA, or the first tile of a conversion, still has something to write.
    #[inline(always)]
    pub(crate) fn writes_by_itself(&self) -> bool {
        self.transfer.is_some() || self.conversion.as_ref().is_some_and(|it| it.ready != NEVER)
    }

    /// Whether type 2 takes the dots that are written.
    pub(crate) fn takes_dots(&self) -> bool {
        self.control & (ON | CONVERT | AUTOMATIC) == ON | CONVERT
    }

    /// SDA.
    pub(crate) fn source(&self) -> u32 {
        let [low, middle, high] = self.source;
        u32::from_le_bytes([low, middle, high, 0])
    }

    /// DDA.
    pub(crate) fn destination(&self) -> u32 {
        let [low, middle, high] = self.destination;
        u32::from_le_bytes([low, middle, high, 0])
    }

    /// The memory for which a running DMA with priority makes the processor wait. The bit is only
    /// for a DMA between BW-RAM and I-RAM.
    fn uses(&self) -> Uses {
        let waits = self.transfer.as_ref().is_some_and(|it| it.priority && it.source != End::Rom);
        Uses { rom: false, bw_ram: waits, i_ram: waits }
    }
}

impl Chip {
    /// Writes $2230 to $2239. All that came before was done. Some of them belong to both
    /// processors, and who writes them makes no difference.
    pub(crate) fn write_dma(&mut self, register: u16, value: u8, clock: u64) {
        let at = usize::from(register & 0xF);
        match register {
            0x2230 => {
                self.dma.control = value;
                // "... and Clear Parameters?" (fullsnes). That any write to it does is a guess.
                self.dma.rows.start();
                if value & (ON | CONVERT) != ON {
                    self.dma.transfer = None;
                }
                if value & (CONVERT | AUTOMATIC) != CONVERT | AUTOMATIC {
                    self.dma.conversion = None;
                }
            }
            0x2231 => {
                self.dma.parameters = value & !END;
                if value & END != 0 {
                    self.dma.conversion = None;
                }
            }
            0x2232..=0x2234 => self.dma.source[at - 2] = value,
            0x2235..=0x2237 => {
                self.dma.destination[at - 5] = value;
                self.start_dma(register, clock);
            }
            0x2238 | 0x2239 => self.dma.length[at - 8] = value,
            _ => {}
        }
        self.find_costs();
    }

    fn start_dma(&mut self, register: u16, clock: u64) {
        let control = self.dma.control;
        let to_bw_ram = control & TO_BW_RAM != 0;
        match (register, control & CONVERT != 0) {
            (0x2236, true) if control & AUTOMATIC != 0 => {
                self.dma.conversion = Some(Conversion::new(&self.dma, clock));
            }
            (0x2236, true) => self.dma.rows.start(),
            (0x2236, false) if !to_bw_ram && control & ON != 0 => self.start_transfer(clock),
            (0x2237, false) if to_bw_ram && control & ON != 0 => self.start_transfer(clock),
            _ => {}
        }
    }

    fn start_transfer(&mut self, clock: u64) {
        let control = self.dma.control;
        let (source, destination) = (self.dma.source(), self.dma.destination());
        let (source, from) = match control & 3 {
            0 => (End::Rom, self.map.rom(source)),
            1 => (End::BwRam, source),
            2 => (End::IRam, source),
            _ => return,
        };
        let to = if control & TO_BW_RAM != 0 { End::BwRam } else { End::IRam };
        if source == to {
            return;
        }
        self.dma.transfer = None;
        let left = u16::from_le_bytes(self.dma.length);
        if left == 0 {
            self.signals.flags |= own::DMA;
            return;
        }
        let clocks = match (source, to) {
            (End::Rom, End::IRam) => DMA_FAST,
            _ => DMA_SLOW,
        };
        self.dma.transfer = Some(Transfer {
            source,
            destination: to,
            from,
            to: destination,
            left,
            next: clock + clocks,
            clocks,
            priority: control & PRIORITY != 0,
        });
    }

    /// Moves all bytes up to a time, and sets the flag after the last one.
    pub(crate) fn move_bytes(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        let Some(transfer) = &mut self.dma.transfer else { return };
        while transfer.next <= clock {
            let value = match transfer.source {
                End::Rom => map::rom_byte(rom, transfer.from & 0x7F_FFFF),
                End::BwRam => map::in_ram(transfer.from, ram.len()).map_or(0, |at| ram[at]),
                End::IRam => self.i_ram[transfer.from as usize % self.i_ram.len()],
            };
            match transfer.destination {
                End::IRam => self.i_ram[transfer.to as usize % self.i_ram.len()] = value,
                _ => {
                    if let Some(at) = map::in_ram(transfer.to, ram.len()) {
                        ram[at] = value;
                    }
                }
            }
            transfer.from += 1;
            transfer.to += 1;
            transfer.next += transfer.clocks;
            transfer.left -= 1;
            if transfer.left == 0 {
                self.dma.transfer = None;
                self.signals.flags |= own::DMA;
                self.find_costs();
                return;
            }
        }
    }

    /// Works out what accesses cost, after something that this depends on has changed.
    pub(crate) fn find_costs(&mut self) {
        self.costs = crate::timing::Costs::new(self.main_uses, self.dma.uses());
    }
}
