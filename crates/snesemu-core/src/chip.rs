//! The chips in cartridges, as the [`Bus`](crate::bus) uses them. Each one is a crate of its own,
//! and this says which of its addresses, times and signals are the console's.
//!
//! A chip runs when the main processor uses an address that is its own, and when it could next
//! give an interrupt. It borrows the cartridge's ROM and RAM for that time. A game without a chip
//! has no address or time for one.
//!
//! **Three things keep it from being asked when its answer is known:**
//!
//! - **Memory that it [leaves to the main processor](Chip::left)** is read and written without it.
//! - **An SA-1 whose program only waits** is not run for reads ([`Chip::waits`]).
//! - **A Super FX runs ahead** at its next event ([`Chip::run_event`]), so that the next one comes much
//!   later. It knows what its status was at each time, and goes back for anything else that could
//!   show or change what it did ([`Ahead`]). [`Chip::run_to`] also goes back, so that states and frames
//!   never have anything that comes later.

use forge_state::{StateIo, Stateful};
use snes_cx4::{Cx4, Rate};
use snes_dsp1::{Dsp1, Wiring};
use snes_gsu::{Ahead, Gsu, Model, Place, mirror, vector};
use snes_obc1::Obc1;
use snes_sa1::Sa1;
use snes_sdd1::Sdd1;
use snes_spc7110::Spc7110;
use snes_srtc::Srtc;

use crate::cartridge::{ChipKind, Error, Map, PAGE_BITS, Video};
use crate::nec::{Added, Nec, NecChips, Port};

/// Games with more ROM than this have a GSU-2 here, and others a GSU-1. The header does not say which
/// it is, so this is a guess. Only the GSU-2 reaches more.
const GSU_1_ROM: usize = 0x10_0000;

/// A DSP-1 in a LoROM cartridge with more ROM than this is connected in another way.
const DSP_1_LOROM: usize = 0x10_0000;

/// How far ahead a Super FX runs at most, in clocks. Looking further saves nothing more, and needs more
/// memory for what could be undone.
const FARTHEST: u64 = 2000;

/// How a chip of NEC's kind is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wires {
    Dsp(Wiring),
    /// fullsnes has its registers at 0 and 1 in "60-6x", and its memory at $0000-$0FFF in $68-$6F,
    /// also in the banks $80 higher. That the registers are in $60-$67 is a guess.
    St010,
}

impl Wires {
    /// The header does not say which board it is. For a DSP-1, this is a guess from its map and size.
    const fn of(which: Nec, map: Map, rom_size: usize) -> Self {
        Self::Dsp(match (which, map) {
            (Nec::St010, _) => return Self::St010,
            (Nec::Dsp2 | Nec::Dsp3, _) => Wiring::LoRom20,
            (Nec::Dsp1, Map::LoRom) if rom_size > DSP_1_LOROM => Wiring::LargeLoRom,
            (_, Map::LoRom | Map::SlotLoRom) => Wiring::LoRom30,
            (_, Map::HiRom | Map::ExHiRom) => Wiring::HiRom00To1F,
        })
    }

    /// Whether an address is in a page of 8 KB that the chip has.
    fn has(self, address: u32) -> bool {
        match self {
            Self::Dsp(wiring) => wiring.port(address).is_some(),
            Self::St010 => address & 0x70_E000 == 0x60_0000,
        }
    }

    fn port(self, address: u32) -> Option<Port> {
        match self {
            Self::Dsp(wiring) => Some(match wiring.port(address)? {
                snes_dsp1::Port::Data => Port::Data,
                snes_dsp1::Port::Status => Port::Status,
            }),
            Self::St010 => match (address & 0x08_0000 != 0, address & 0xFFFF) {
                _ if !self.has(address) => None,
                (false, 0) => Some(Port::Data),
                (false, 1) => Some(Port::Status),
                (true, at @ 0..0x1000) => Some(Port::Memory(at as u16)),
                _ => None,
            },
        }
    }
}

/// What a page of 8 KB has while the chip leaves that memory to the main processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direct {
    /// The cartridge's ROM from here on.
    Rom(u32),
    /// Its RAM.
    Ram(u32),
}

/// The memory that the chip leaves to the main processor. Reading it changes nothing in the chip, and
/// neither does writing it. Only what a chip is asked ([`Chip::is_plain`] says what is not) can change this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Left {
    /// Whether [`Direct::Rom`] counts now.
    pub rom: bool,
    /// Whether [`Direct::Ram`] counts now.
    pub ram: bool,
    /// The registers that [`Chip::direct`] depends on.
    pub banks: [u8; 4],
}

/// A cartridge's chip. Its state is the crate's own section.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Chip {
    Cx4(Box<Cx4>),
    /// It can have run ahead of the main processor. That is no part of its state.
    SuperFx(Box<Gsu>, Model, Box<Ahead>),
    Sa1(Box<Sa1>),
    /// Our own DSP-1, when no other crate has one.
    Dsp1(Box<Dsp1>, Wiring),
    /// One from another crate.
    Nec(Added, Wires),
    Sdd1(Box<Sdd1>),
    Spc7110(Box<Spc7110>),
    Obc1(Obc1),
    Srtc(Box<Srtc>),
}

impl Stateful for Chip {
    /// Which chip it is, and what it was made with, has to be the same.
    fn state(&mut self, io: &mut StateIo) {
        match self {
            Self::Cx4(chip) => chip.state(io),
            Self::SuperFx(gsu, _, ahead) => {
                gsu.state(io);
                if io.loading() {
                    ahead.forget(0);
                }
            }
            Self::Sa1(sa1) => sa1.state(io),
            Self::Dsp1(dsp, _) => dsp.state(io),
            Self::Nec(chip, _) => chip.state(io),
            Self::Sdd1(chip) => chip.state(io),
            Self::Spc7110(chip) => chip.state(io),
            Self::Obc1(chip) => chip.state(io),
            Self::Srtc(chip) => chip.state(io),
        }
    }
}

impl Chip {
    /// What the battery keeps besides the cartridge's RAM: the chip's clock or its [`Chip::memory`], if it
    /// has one. For a clock, this stays right until the game changes it: it has a time too,
    /// and the clock goes on from there when it is put back.
    pub(crate) fn kept(&mut self, clock: u64) -> Option<Vec<u8>> {
        match self {
            Self::Spc7110(chip) => chip.battery(clock).map(|kept| kept.to_vec()),
            Self::Srtc(chip) => Some(chip.battery(clock).to_vec()),
            Self::Nec(chip, _) => chip.0.battery().map(<[u8]>::to_vec),
            _ => None,
        }
    }

    /// Its own memory that a battery keeps, which can change at any time.
    pub(crate) fn memory(&self) -> Option<&[u8]> {
        match self {
            Self::Nec(chip, _) => chip.0.battery(),
            _ => None,
        }
    }

    /// Puts that back. `time` is what time it is now.
    pub(crate) fn load_kept(&mut self, kept: &[u8], time: u64, clock: u64) -> bool {
        match self {
            Self::Spc7110(chip) => chip.load_battery(kept, time, clock),
            Self::Srtc(chip) => chip.load_battery(kept, time, clock),
            Self::Nec(chip, _) => {
                let fits = chip.0.battery().is_some_and(|memory| memory.len() == kept.len());
                if fits {
                    chip.0.load_battery(kept);
                }
                fits
            }
            _ => false,
        }
    }

    /// Whether writing to an address can change its clock.
    pub(crate) fn is_clock(&self, address: u32) -> bool {
        match self {
            Self::Spc7110(chip) => {
                chip.rtc().is_some() && matches!(address as u16, 0x4840..=0x4842)
            }
            Self::Srtc(_) => address & 0xFFFF == 0x2801,
            _ => false,
        }
    }
}

impl Chip {
    /// The tags of its sections in a state.
    pub(crate) fn tags(&self) -> Vec<[u8; 4]> {
        match self {
            Self::Cx4(_) => vec![*b"CX4 "],
            Self::SuperFx(..) => vec![*b"GSU "],
            Self::Sa1(_) => vec![*b"SA1 "],
            Self::Dsp1(..) => vec![*b"DSP1"],
            Self::Nec(..) => vec![*b"NEC "],
            Self::Sdd1(_) => vec![*b"SDD1"],
            Self::Spc7110(chip) if chip.rtc().is_some() => vec![*b"7110", *b"4513"],
            Self::Spc7110(_) => vec![*b"7110"],
            Self::Obc1(_) => vec![*b"OBC1"],
            Self::Srtc(_) => vec![*b"SRTC"],
        }
    }

    /// Whether all of the cartridge is behind it. Otherwise, the rest is as without a chip.
    pub(crate) const fn has_cartridge(&self) -> bool {
        !matches!(self, Self::Dsp1(..) | Self::Nec(..) | Self::Obc1(_) | Self::Srtc(_))
    }

    /// Whether a chip that was loaded can be like this, after it ran up to a time. Others could have
    /// to run for any time at once.
    pub(crate) fn fits(&self, clock: u64) -> bool {
        match self {
            Self::Cx4(chip) => chip.fits(clock),
            Self::SuperFx(gsu, ..) => gsu.fits(clock),
            Self::Sa1(sa1) => sa1.time() == clock,
            Self::Dsp1(dsp, _) => dsp.fits(clock),
            Self::Nec(chip, _) => chip.0.fits(clock),
            // It has no time.
            Self::Sdd1(_) | Self::Obc1(_) => true,
            Self::Spc7110(chip) => chip.fits(clock),
            Self::Srtc(chip) => chip.clock() == clock,
        }
    }

    /// The chip as it is turned on, at master clock 0. `chips` are from another crate.
    ///
    /// # Errors
    /// It is only in another crate, and this is not here.
    pub(crate) fn new(
        kind: ChipKind,
        video: Video,
        map: Map,
        rom_size: usize,
        time: u64,
        chips: NecChips,
    ) -> Result<Self, Error> {
        Ok(match kind {
            ChipKind::Cx4 => Self::Cx4(Box::new(Cx4::new(match video {
                Video::Ntsc => Rate::NTSC,
                Video::Pal => Rate::PAL,
            }))),
            ChipKind::SuperFx => {
                let model = if rom_size > GSU_1_ROM { Model::Gsu2 } else { Model::Gsu1 };
                Self::SuperFx(Box::new(Gsu::new(model)), model, Box::default())
            }
            ChipKind::Sa1 => Self::Sa1(Box::new(Sa1::new(match video {
                Video::Ntsc => snes_sa1::Region::Ntsc,
                Video::Pal => snes_sa1::Region::Pal,
            }))),
            ChipKind::Nec(which) => match (chips(which, video), Wires::of(which, map, rom_size)) {
                (Some(chip), wires) => Self::Nec(Added(chip), wires),
                (None, Wires::Dsp(wiring)) if which == Nec::Dsp1 => {
                    Self::Dsp1(Box::new(Dsp1::new()), wiring)
                }
                (None, _) => return Err(Error::Chip(which.name())),
            },
            ChipKind::Sdd1 => Self::Sdd1(Box::new(Sdd1::new())),
            ChipKind::Spc7110 { clock: false } => Self::Spc7110(Box::new(Spc7110::new())),
            ChipKind::Spc7110 { clock: true } => {
                let rate = match video {
                    Video::Ntsc => snes_spc7110::Rate::NTSC,
                    Video::Pal => snes_spc7110::Rate::PAL,
                };
                Self::Spc7110(Box::new(Spc7110::with_rtc(time, rate)))
            }
            ChipKind::Obc1 => Self::Obc1(Obc1::new()),
            ChipKind::Srtc => Self::Srtc(Box::new(Srtc::new(
                time,
                match video {
                    Video::Ntsc => snes_srtc::Rate::NTSC,
                    Video::Pal => snes_srtc::Rate::PAL,
                },
            ))),
        })
    }

    /// Whether it answers at an address. What it says is the same for all of a page of 8 KB, and
    /// never changes.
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
            Self::SuperFx(_, model, _) => {
                matches!(model.place(address), Place::Rom(_) | Place::Ram(_))
            }
            // A window of the RAM, the RAM, and the ROM in its blocks.
            Self::Sa1(_) => match bank {
                0x00..=0x3F | 0x80..=0xBF => low >= 0x6000,
                0x40..=0x4F | 0xC0..=0xFF => true,
                _ => false,
            },
            Self::Dsp1(_, wiring) => wiring.port(address).is_some(),
            Self::Nec(_, wires) => wires.has(address),
            Self::Obc1(_) => bank & 0x40 == 0 && (0x6000..0x8000).contains(&low),
            Self::Srtc(_) => false,
            Self::Sdd1(chip) => {
                matches!(chip.place(address), snes_sdd1::Place::Rom(_) | snes_sdd1::Place::Ram(_))
            }
            Self::Spc7110(chip) => !matches!(
                chip.place(address),
                snes_spc7110::Place::Registers | snes_spc7110::Place::Nothing
            ),
        }
    }

    /// The memory that it leaves to the main processor now. It can leave less than it could, and never
    /// more.
    pub(crate) fn left(&self) -> Left {
        let all = Left { rom: true, ram: true, banks: [0; 4] };
        match self {
            Self::Cx4(chip) => Left { rom: chip.is_quiet(), ram: false, ..all },
            Self::SuperFx(gsu, ..) => Left { rom: !gsu.has_rom(), ram: !gsu.has_ram(), ..all },
            Self::Sa1(sa1) => Left { ram: false, banks: sa1.rom_blocks(), ..all },
            Self::Sdd1(chip) => Left { banks: chip.banks(), ..all },
            Self::Spc7110(chip) => {
                let [first, second, third] = chip.banks();
                Left { ram: chip.has_ram(), banks: [first, second, third, 0], ..all }
            }
            Self::Dsp1(..) | Self::Nec(..) | Self::Obc1(_) | Self::Srtc(_) => Left::default(),
        }
    }

    /// What is in the page of an address that the chip answers for, while it leaves it to the main processor
    /// ([`Chip::left`]). `None` is that the chip always has to be asked.
    pub(crate) fn direct(&self, address: u32, rom: usize, ram: usize) -> Option<Direct> {
        const PAGE: usize = 1 << PAGE_BITS;
        // Then no page has an end of the memory within it.
        let in_rom = |at: Option<usize>| {
            at.filter(|_| rom.is_multiple_of(PAGE)).map(|at| Direct::Rom(at as u32))
        };
        let in_ram = |at: Option<usize>| {
            at.filter(|_| ram >= PAGE && ram.is_power_of_two()).map(|at| Direct::Ram(at as u32))
        };
        match self {
            Self::Cx4(_) => in_rom(Cx4::rom_address(address, rom)),
            Self::SuperFx(_, model, _) => match model.place(address) {
                Place::Rom(at) => in_rom(mirror(at, rom)),
                Place::Ram(at) => in_ram(mirror(at, ram)),
                Place::Registers | Place::Nothing => None,
            },
            // The page of the vectors.
            Self::Sa1(_) if address >> PAGE_BITS == 0xFFFF >> PAGE_BITS => None,
            Self::Sa1(sa1) => in_rom(sa1.rom_address(address, rom)),
            Self::Sdd1(chip) => match chip.place(address) {
                snes_sdd1::Place::Ram(at) => in_ram(snes_sdd1::mirror(at, ram)),
                _ => in_rom(chip.rom_address(address, rom)),
            },
            Self::Spc7110(chip) => match chip.place(address) {
                snes_spc7110::Place::Ram(at) => in_ram(snes_spc7110::mirror(at, ram)),
                _ => in_rom(chip.rom_address(address, rom)),
            },
            Self::Dsp1(..) | Self::Nec(..) | Self::Obc1(_) | Self::Srtc(_) => None,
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
            Self::Cx4(_)
            | Self::SuperFx(..)
            | Self::Dsp1(..)
            | Self::Nec(..)
            | Self::Sdd1(_)
            | Self::Spc7110(_)
            | Self::Obc1(_)
            | Self::Srtc(_) => None,
            Self::Sa1(sa1) => sa1.vector(address, clock, rom, ram),
        }
    }

    /// Whether it has a register at an address between the console's own ($2200 to $3FFF, and from
    /// $4380 on).
    pub(crate) fn has_register(&self, address: u16) -> bool {
        match self {
            Self::Cx4(_) | Self::Dsp1(..) | Self::Nec(..) | Self::Obc1(_) => false,
            Self::Srtc(_) => matches!(address, 0x2800 | 0x2801),
            Self::Sdd1(chip) => chip.place(address.into()) == snes_sdd1::Place::Registers,
            Self::Spc7110(chip) => chip.place(address.into()) == snes_spc7110::Place::Registers,
            // Its registers and its own RAM.
            Self::Sa1(_) => matches!(address, 0x2200..0x2400 | 0x3000..0x3800),
            Self::SuperFx(_, model, _) => model.place(address.into()) == Place::Registers,
        }
    }

    /// Whether using an address leaves the chip as it is. Then its interrupt, its time and what it
    /// leaves to the main processor do not have to be looked at.
    pub(crate) fn is_plain(&self, address: u32) -> bool {
        match self {
            Self::Cx4(chip) => chip.is_quiet() && address & 0x8000 != 0,
            Self::SuperFx(gsu, model, _) => match model.place(address) {
                Place::Rom(_) => !gsu.has_rom(),
                Place::Ram(_) => !gsu.has_ram(),
                Place::Registers | Place::Nothing => false,
            },
            Self::Sa1(_) => Self::is_sa1_rom(address),
            // These have no interrupt either, but their registers have banks.
            Self::Sdd1(chip) => chip.place(address) != snes_sdd1::Place::Registers,
            Self::Spc7110(chip) => chip.place(address) != snes_spc7110::Place::Registers,
            // They have no interrupt.
            Self::Dsp1(..) | Self::Nec(..) | Self::Obc1(_) | Self::Srtc(_) => true,
        }
    }

    /// Whether reading at a time leaves the chip as it is, at any address.
    pub(crate) fn waits(&self, clock: u64) -> bool {
        match self {
            Self::Sa1(sa1) => sa1.waits(clock),
            _ => false,
        }
    }

    /// Time up to which an SA-1 waits (inclusive), or `0` for other chips / active SA-1.
    pub(crate) fn sa1_waits_until(&self) -> u64 {
        match self {
            Self::Sa1(sa1) => sa1.waits_until(),
            _ => 0,
        }
    }

    /// Whether `address` is a readable SA-1 address whose value cannot change until `clock`.
    pub(crate) fn is_sa1_still(&self, address: u32, clock: u64, rom: &[u8], ram: &[u8]) -> bool {
        match self {
            Self::Sa1(sa1) => sa1.waits(clock) && sa1.peek(address, rom, ram).is_some(),
            _ => false,
        }
    }

    /// Whether this chip is a Super FX.
    pub(crate) const fn is_super_fx(&self) -> bool {
        matches!(self, Self::SuperFx(..))
    }

    /// Sets the Super FX clock speed multiplier in percent (`100` = stock hardware).
    pub(crate) fn set_superfx_speed(&mut self, percent: u32) {
        if let Self::SuperFx(gsu, _, ahead) = self {
            gsu.set_speed_percent(percent);
            ahead.forget(0);
        }
    }

    /// Whether `address` is a running Super FX's SFR low byte (`Some(0)`) or high byte when
    /// its raw IRQ flag is clear (`Some(1)`).
    pub(crate) fn gsu_status_byte(&self, address: u32) -> Option<u8> {
        match self {
            Self::SuperFx(gsu, ..) if gsu.running() => {
                let byte = gsu.status_byte(address)?;
                (byte == 0 || !gsu.irq_flag()).then_some(byte)
            }
            _ => None,
        }
    }

    /// Ensures a running Super FX has looked ahead (up to `FARTHEST`) and returns
    /// the time up to which `GO` stays set, or `0` if not ahead.
    pub(crate) fn gsu_still_until(
        &mut self,
        clock: u64,
        need_high: bool,
        rom: &[u8],
        ram: &mut [u8],
    ) -> u64 {
        match self {
            Self::SuperFx(gsu, _, ahead) => {
                ahead.look_running(gsu, clock, clock + FARTHEST, need_high, rom, ram)
            }
            _ => 0,
        }
    }

    /// Something else changes the cartridge's RAM. Its next event can be earlier then.
    pub(crate) fn forget(&mut self) {
        if let Self::Sa1(sa1) = self {
            sa1.forget();
        }
    }

    /// Whether an address is ROM that the main processor can read without changing anything, and that stays
    /// the same until it or DMA writes to the chip. It can say no for one that is.
    pub(crate) fn is_still(&self, address: u32, rom: &[u8], ram: &[u8]) -> bool {
        match self {
            Self::Cx4(chip) => self.is_plain(address) && chip.peek(address, rom, ram).is_some(),
            Self::SuperFx(_, model, _) => {
                matches!(model.place(address), Place::Rom(_)) && self.is_plain(address)
            }
            Self::Sa1(sa1) => {
                Self::is_sa1_rom(address) && sa1.rom_address(address, rom.len()).is_some()
            }
            Self::Sdd1(chip) => chip.rom_address(address, rom.len()).is_some(),
            Self::Spc7110(chip) => chip.rom_address(address, rom.len()).is_some(),
            // Their addresses here have no ROM.
            Self::Dsp1(..) | Self::Nec(..) | Self::Obc1(_) | Self::Srtc(_) => false,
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
            Self::SuperFx(gsu, model, ahead) => match model.place(address) {
                Place::Nothing => None,
                Place::Registers => ahead.status_byte(gsu, address, clock).or_else(|| {
                    ahead.settle(gsu, clock, rom, ram);
                    gsu.read(address, clock, rom, ram)
                }),
                Place::Rom(at) => {
                    if gsu.has_rom() {
                        ahead.reach(gsu, clock, rom, ram);
                    }
                    if gsu.has_rom() {
                        Some(vector(address))
                    } else {
                        mirror(at, rom.len()).map(|at| rom[at])
                    }
                }
                Place::Ram(at) => {
                    if gsu.has_ram() {
                        ahead.reach(gsu, clock, rom, ram);
                    }
                    // It is open bus while the GSU has it. No document says so: it is a guess.
                    let at = mirror(at, ram.len()).filter(|_| !gsu.has_ram());
                    at.map(|at| ram[at])
                }
            },
            Self::Sa1(sa1) if sa1.waits(clock) => sa1.peek(address, rom, ram),
            // Only its blocks matter for the ROM, and only the main processor changes them.
            Self::Sa1(sa1) if Self::is_sa1_rom(address) => {
                sa1.rom_address(address, rom.len()).map(|at| rom[at])
            }
            Self::Sa1(sa1) => sa1.read(address, clock, rom, ram),
            Self::Dsp1(dsp, wiring) => wiring.port(address).map(|port| dsp.read(port, clock)),
            Self::Nec(chip, wires) => wires.port(address).map(|port| chip.0.read(port, clock)),
            Self::Sdd1(chip) => chip.read(address, rom, ram),
            Self::Spc7110(chip) => chip.read(address, clock, rom, ram),
            Self::Obc1(chip) => Some(chip.read(address as usize & 0x1FFF, ram)),
            Self::Srtc(chip) => (address & 0xFFFF == 0x2800).then(|| chip.read(clock)),
        }
    }

    /// The byte that the chip gives to a DMA from the A-bus, if it does that for this address.
    pub(crate) fn dma_read(&mut self, channel: usize, address: u32, rom: &[u8]) -> Option<u8> {
        match self {
            Self::Sdd1(chip) => chip.dma_read(channel, address, rom),
            _ => None,
        }
    }

    /// Sees that the main processor writes to a register of the DMA.
    pub(crate) fn watch_dma(&mut self, address: u16, value: u8) {
        if let Self::Sdd1(chip) = self {
            chip.watch(address, value);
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
            Self::SuperFx(gsu, model, ahead) => match model.place(address) {
                Place::Registers => {
                    ahead.settle(gsu, clock, rom, ram);
                    gsu.write(address, value, clock, rom, ram);
                }
                Place::Ram(at) => {
                    if gsu.has_ram() {
                        ahead.reach(gsu, clock, rom, ram);
                    }
                    if let Some(at) = mirror(at, ram.len()).filter(|_| !gsu.has_ram()) {
                        ram[at] = value;
                    }
                }
                Place::Nothing | Place::Rom(_) => {}
            },
            Self::Sa1(sa1) => sa1.write(address, value, clock, rom, ram),
            Self::Dsp1(dsp, wiring) => {
                if let Some(port) = wiring.port(address) {
                    dsp.write(port, value, clock);
                }
            }
            Self::Nec(chip, wires) => {
                if let Some(port) = wires.port(address) {
                    chip.0.write(port, value, clock);
                }
            }
            Self::Sdd1(chip) => chip.write(address, value, ram),
            Self::Spc7110(chip) => chip.write(address, value, clock, rom, ram),
            Self::Obc1(chip) => chip.write(address as usize & 0x1FFF, value, ram),
            Self::Srtc(chip) => {
                if address & 0xFFFF == 0x2801 {
                    chip.write(value, clock);
                }
            }
        }
    }

    /// Does what its next event is for, when it has come. After this, only its interrupt, its next event and
    /// [`Chip::left`] can be used without one of the other calls. It can be ahead.
    pub(crate) fn run_event(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        match self {
            Self::SuperFx(gsu, _, ahead) => {
                ahead.look(gsu, clock, clock + FARTHEST, rom, ram);
            }
            _ => self.run_to(clock, rom, ram),
        }
    }

    /// Runs exactly to a time. If it was ahead, it goes back.
    pub(crate) fn run_to(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        match self {
            Self::Cx4(chip) => chip.run_to(clock, rom, ram),
            Self::SuperFx(gsu, _, ahead) => ahead.settle(gsu, clock, rom, ram),
            Self::Sa1(sa1) => sa1.run_to(clock, rom, ram),
            Self::Dsp1(dsp, _) => dsp.run_to(clock),
            Self::Nec(chip, _) => chip.0.run_to(clock),
            Self::Sdd1(_) | Self::Obc1(_) => {}
            Self::Spc7110(chip) => chip.run_to(clock),
            Self::Srtc(chip) => chip.run_to(clock),
        }
    }

    /// The reset button. It is brought up to that time before.
    pub(crate) fn reset(&mut self, clock: u64) {
        match self {
            Self::Cx4(chip) => chip.reset(clock),
            Self::SuperFx(gsu, _, ahead) => {
                gsu.reset(clock);
                ahead.forget(clock);
            }
            Self::Sa1(sa1) => sa1.reset(clock),
            Self::Dsp1(dsp, _) => dsp.reset(clock),
            Self::Nec(chip, _) => chip.0.reset(clock),
            Self::Sdd1(chip) => chip.reset(),
            Self::Spc7110(chip) => chip.reset(clock),
            Self::Obc1(chip) => chip.reset(),
            Self::Srtc(chip) => chip.reset(clock),
        }
    }

    /// Whether it asks for an interrupt.
    pub(crate) fn irq(&self) -> bool {
        match self {
            Self::Cx4(chip) => chip.irq(),
            Self::SuperFx(gsu, ..) => gsu.irq(),
            Self::Sa1(sa1) => sa1.irq(),
            Self::Dsp1(..)
            | Self::Nec(..)
            | Self::Sdd1(_)
            | Self::Spc7110(_)
            | Self::Obc1(_)
            | Self::Srtc(_) => false,
        }
    }

    /// When that can next change by itself. It can be too early, and is never too late.
    pub(crate) fn next_event(&self) -> Option<u64> {
        match self {
            Self::Cx4(chip) => chip.next_event(),
            Self::SuperFx(gsu, ..) => gsu.next_event(),
            Self::Sa1(sa1) => sa1.next_event(),
            Self::Dsp1(..)
            | Self::Nec(..)
            | Self::Sdd1(_)
            | Self::Spc7110(_)
            | Self::Obc1(_)
            | Self::Srtc(_) => None,
        }
    }

    /// What a game used that is not known, if anything, for tests and tools.
    pub(crate) fn unknown(&self) -> Option<String> {
        match self {
            Self::SuperFx(..) | Self::Sa1(_) | Self::Sdd1(_) | Self::Obc1(_) => None,
            Self::Nec(chip, _) => chip.0.unknown(),
            Self::Srtc(chip) => chip.unknown().map(|command| format!("command {command:X}")),
            Self::Dsp1(dsp, _) => {
                // What comes after the first one can be wrong.
                let first = dsp.log().first_missing;
                let too_early = dsp.log().too_early;
                let bytes = || dsp.log().not_answered().map(|byte| format!(" {byte:02X}"));
                match (first, dsp.log().not_answered().next().is_some() || too_early != 0) {
                    (None, false) => None,
                    (first, _) => Some(format!(
                        "first missing command {}, not answered:{}, {too_early} too early",
                        first.map_or("none".into(), |byte| format!("{byte:02X}")),
                        bytes().collect::<String>(),
                    )),
                }
            }
            Self::Spc7110(chip) => {
                let missing = chip.missing();
                (missing.count != 0).then(|| format!("{} of mode {}", missing.count, missing.mode))
            }
            Self::Cx4(chip) => (chip.unknown.count != 0).then(|| {
                format!(
                    "{} instructions, the last one {:04X}",
                    chip.unknown.count, chip.unknown.last
                )
            }),
        }
    }
}
