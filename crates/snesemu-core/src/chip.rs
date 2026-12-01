//! The chips in cartridges, as the [`Bus`](crate::bus) uses them. Each one is a crate of its own,
//! and this says which of its addresses, times and signals are the console's.
//!
//! A chip runs when the main processor uses an address that is its own, and when it could next
//! give an interrupt. It borrows the cartridge's ROM and RAM for that time. A game without a chip
//! has no address or time for one.

use forge_state::{StateIo, Stateful};
use snes_cx4::{Cx4, Rate};
use snes_gsu::{Gsu, Model, Place, mirror, vector};
use snes_sa1::Sa1;

use crate::cartridge::{ChipKind, Video};

/// Games with more ROM than this have a GSU-2 here, and others a GSU-1. The header does not say which
/// it is, so this is a guess. Only the GSU-2 reaches more.
const GSU_1_ROM: usize = 0x10_0000;

/// A cartridge's chip. Its state is the crate's own section.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Chip {
    Cx4(Box<Cx4>),
    SuperFx(Box<Gsu>, Model),
    Sa1(Box<Sa1>),
}

impl Stateful for Chip {
    /// Which chip it is, and what it was made with, has to be the same.
    fn state(&mut self, io: &mut StateIo) {
        match self {
            Self::Cx4(chip) => chip.state(io),
            Self::SuperFx(gsu, _) => gsu.state(io),
            Self::Sa1(sa1) => sa1.state(io),
        }
    }
}

impl Chip {
    /// The tag of its section in a state.
    pub(crate) const fn tag(&self) -> [u8; 4] {
        match self {
            Self::Cx4(_) => *b"CX4 ",
            Self::SuperFx(..) => *b"GSU ",
            Self::Sa1(_) => *b"SA1 ",
        }
    }

    /// Whether a chip that was loaded can be like this, after it ran up to a time. Others could have
    /// to run for any time at once.
    pub(crate) fn fits(&self, clock: u64) -> bool {
        match self {
            Self::Cx4(chip) => chip.fits(clock),
            Self::SuperFx(gsu, _) => gsu.fits(clock),
            Self::Sa1(sa1) => sa1.time() == clock,
        }
    }

    /// The chip as it is turned on, at master clock 0.
    pub(crate) fn new(kind: ChipKind, video: Video, rom_size: usize) -> Self {
        match kind {
            ChipKind::Cx4 => Self::Cx4(Box::new(Cx4::new(match video {
                Video::Ntsc => Rate::NTSC,
                Video::Pal => Rate::PAL,
            }))),
            ChipKind::SuperFx => {
                let model = if rom_size > GSU_1_ROM { Model::Gsu2 } else { Model::Gsu1 };
                Self::SuperFx(Box::new(Gsu::new(model)), model)
            }
            ChipKind::Sa1 => Self::Sa1(Box::new(Sa1::new(match video {
                Video::Ntsc => snes_sa1::Region::Ntsc,
                Video::Pal => snes_sa1::Region::Pal,
            }))),
        }
    }

    /// Whether it answers at an address. Otherwise, the cartridge's map says what is there, but for
    /// its RAM, which only the chip gives. What it says is the same for all of a page of 8 KB.
    pub(crate) fn answers(&self, address: u32) -> bool {
        let (bank, low) = (address >> 16, address & 0xFFFF);
        match self {
            // Its RAM and registers, the ROM, which it can keep for itself, and the cartridge's RAM.
            // Everything else is open bus (the crate's documentation).
            Self::Cx4(_) => match bank {
                0x00..=0x3F | 0x80..=0xBF => low >= 0x6000,
                0x40..=0x7D | 0xC0..=0xFF => true,
                _ => false,
            },
            Self::SuperFx(_, model) => {
                matches!(model.place(address), Place::Rom(_) | Place::Ram(_))
            }
            // A window of the RAM, the RAM, and the ROM in its blocks.
            Self::Sa1(_) => match bank {
                0x00..=0x3F | 0x80..=0xBF => low >= 0x6000,
                0x40..=0x4F | 0xC0..=0xFF => true,
                _ => false,
            },
        }
    }

    /// Whether an address is in the SA-1's ROM, and not one of the four bytes of vectors that it
    /// can replace. That the main processor sees these also as data is the crate's conclusion.
    fn is_sa1_rom(address: u32) -> bool {
        let rom = address >= 0xC0_0000 || address & 0x40_8000 == 0x8000;
        rom && !matches!(address, 0xFFEA..=0xFFEB | 0xFFEE..=0xFFEF)
    }

    /// What the main processor reads for a byte of a vector, if the chip replaces it.
    pub(crate) fn vector(
        &mut self,
        address: u32,
        clock: u64,
        rom: &[u8],
        ram: &mut [u8],
    ) -> Option<u8> {
        match self {
            Self::Cx4(_) | Self::SuperFx(..) => None,
            Self::Sa1(sa1) => sa1.vector(address, clock, rom, ram),
        }
    }

    /// Whether it has a register at an address between the console's own ($2200 to $3FFF, and from
    /// $4380 on).
    pub(crate) fn has_register(&self, address: u16) -> bool {
        match self {
            Self::Cx4(_) => false,
            // Its registers and its own RAM.
            Self::Sa1(_) => matches!(address, 0x2200..0x2400 | 0x3000..0x3800),
            Self::SuperFx(_, model) => model.place(address.into()) == Place::Registers,
        }
    }

    /// Whether using an address leaves the chip as it is. Then its interrupt and its time do not
    /// have to be looked at.
    pub(crate) fn is_plain(&self, address: u32) -> bool {
        match self {
            Self::Cx4(chip) => chip.is_quiet() && address & 0x8000 != 0,
            Self::SuperFx(gsu, model) => match model.place(address) {
                Place::Rom(_) => !gsu.has_rom(),
                Place::Ram(_) => !gsu.has_ram(),
                Place::Registers | Place::Nothing => false,
            },
            Self::Sa1(_) => Self::is_sa1_rom(address),
        }
    }

    /// Reads a byte at a time, if something is there.
    pub(crate) fn read(
        &mut self,
        address: u32,
        clock: u64,
        rom: &[u8],
        ram: &mut [u8],
    ) -> Option<u8> {
        match self {
            Self::Cx4(chip) => chip.read(address, clock, rom, ram),
            Self::SuperFx(gsu, model) => match model.place(address) {
                Place::Nothing => None,
                Place::Registers => gsu.read(address, clock, rom, ram),
                Place::Rom(at) => {
                    if gsu.has_rom() {
                        gsu.run_to(clock, rom, ram);
                    }
                    if gsu.has_rom() {
                        Some(vector(address))
                    } else {
                        mirror(at, rom.len()).map(|at| rom[at])
                    }
                }
                Place::Ram(at) => {
                    if gsu.has_ram() {
                        gsu.run_to(clock, rom, ram);
                    }
                    // It is open bus while the GSU has it. No document says so: it is a guess.
                    let at = mirror(at, ram.len()).filter(|_| !gsu.has_ram());
                    at.map(|at| ram[at])
                }
            },
            // Only its blocks matter for the ROM, and only the main processor changes them.
            Self::Sa1(sa1) if Self::is_sa1_rom(address) => {
                sa1.rom_address(address, rom.len()).map(|at| rom[at])
            }
            Self::Sa1(sa1) => sa1.read(address, clock, rom, ram),
        }
    }

    /// Writes a byte at a time.
    pub(crate) fn write(
        &mut self,
        address: u32,
        value: u8,
        clock: u64,
        rom: &[u8],
        ram: &mut [u8],
    ) {
        match self {
            Self::Cx4(chip) => chip.write(address, value, clock, rom, ram),
            Self::SuperFx(gsu, model) => match model.place(address) {
                Place::Registers => gsu.write(address, value, clock, rom, ram),
                Place::Ram(at) => {
                    if gsu.has_ram() {
                        gsu.run_to(clock, rom, ram);
                    }
                    if let Some(at) = mirror(at, ram.len()).filter(|_| !gsu.has_ram()) {
                        ram[at] = value;
                    }
                }
                Place::Nothing | Place::Rom(_) => {}
            },
            Self::Sa1(sa1) => sa1.write(address, value, clock, rom, ram),
        }
    }

    /// Runs up to a time.
    pub(crate) fn run_to(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        match self {
            Self::Cx4(chip) => chip.run_to(clock, rom, ram),
            Self::SuperFx(gsu, _) => gsu.run_to(clock, rom, ram),
            Self::Sa1(sa1) => sa1.run_to(clock, rom, ram),
        }
    }

    /// The reset button. It is brought up to that time before.
    pub(crate) fn reset(&mut self, clock: u64) {
        match self {
            Self::Cx4(chip) => chip.reset(clock),
            Self::SuperFx(gsu, _) => gsu.reset(clock),
            Self::Sa1(sa1) => sa1.reset(clock),
        }
    }

    /// Whether it asks for an interrupt.
    pub(crate) fn irq(&self) -> bool {
        match self {
            Self::Cx4(chip) => chip.irq(),
            Self::SuperFx(gsu, _) => gsu.irq(),
            Self::Sa1(sa1) => sa1.irq(),
        }
    }

    /// When that can next change by itself. It can be too early, and is never too late.
    pub(crate) fn next_event(&self) -> Option<u64> {
        match self {
            Self::Cx4(chip) => chip.next_event(),
            Self::SuperFx(gsu, _) => gsu.next_event(),
            Self::Sa1(sa1) => sa1.next_event(),
        }
    }

    /// What a game used that is not known, if anything, for tests and tools.
    pub(crate) fn unknown(&self) -> Option<String> {
        match self {
            Self::SuperFx(..) | Self::Sa1(_) => None,
            Self::Cx4(chip) => (chip.unknown.count != 0).then(|| {
                format!(
                    "{} instructions, the last one {:04X}",
                    chip.unknown.count, chip.unknown.last
                )
            }),
        }
    }
}
