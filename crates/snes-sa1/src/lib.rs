//! The SA-1: a second, faster 65C816 in cartridges, with its own hardware.
//!
//! [`Sa1`] is all of its state, as plain data, without the ROM and the cartridge's RAM (BW-RAM).
//! The core lends both for each call, always the same ones, and only changes BW-RAM through this
//! crate. **Time is in master clocks** since the console was turned on.
//!
//! # What the core does
//!
//! **It gives the chip these addresses** of the main processor, for reads and writes by the
//! processor, DMA and HDMA. [`Sa1::read`] and [`Sa1::write`] take the time, catch up by themselves,
//! and have the whole list, so it can also give them every address that the console itself does not
//! use:
//!
//! | Banks | Addresses | |
//! |---|---|---|
//! | $00-3F, $80-BF | $2200-23FF | registers |
//! | | $3000-37FF | I-RAM |
//! | | $6000-7FFF | 8 KB of BW-RAM |
//! | | $8000-FFFF | ROM, as LoROM |
//! | $40-4F | all | BW-RAM: 256 KB, four times. **Tiles during a conversion of type 1** |
//! | $C0-FF | all | ROM, as HiROM |
//!
//! A read without a value is open bus. $2000-21FF and $4000-5FFF stay the console's. Nothing is at
//! $50-7D, and the main memory stays in $7E and $7F. The chip never makes the main processor wait.
//! fullsnes says that 3.58 MHz memory may not be used with it.
//!
//! - **ROM does not need to catch up,** but for the vectors below. The core can read it by itself:
//!   [`Sa1::rom_address`] says where an address is. This changes only when the main processor
//!   writes $2220 to $2223, so that is when its table of pages has to be made again (and after a
//!   reset and after loading a state). All other memory needs a [`Sa1::read`] for each byte.
//! - **Vectors of the main processor.** In its `read_vector`, the core calls [`Sa1::vector`] with
//!   the address and the time of that cycle. If it gives a value, that is the byte. If not, the
//!   core reads the address as always. It replaces $00FFEA and $00FFEB (NMI) while bit 4 of SCNT is
//!   set, and $00FFEE and $00FFEF (IRQ) while bit 6 is. The SA-1's program can change both at any
//!   time, so it has to be called for each byte, and not only once. **The chip cannot tell a vector
//!   from data:** VPB is not among its pins (SNESdev Wiki, "SA-1 Pinout"). So it must replace what
//!   any read of these four addresses gives. [`Sa1::read`] does. A core that reads ROM by itself
//!   misses this for data, which no document says that a game needs.
//! - **IRQ.** [`Sa1::irq`] is a level, at the time up to which the chip has run. The core adds it
//!   to the main processor's other IRQ. The cheapest way: when the main processor samples its
//!   interrupts, catch up if [`Sa1::next_event`] has come, and find it again. Find it again after
//!   each call of [`Sa1::read`], [`Sa1::write`], [`Sa1::vector`] or [`Sa1::run_to`] too: it is only
//!   true as long as none was made.
//! - **At the end of a frame,** and before a save, call [`Sa1::run_to`].
//! - **Savestates:** [`Sa1`] is forge's `Stateful`. After loading, [`Sa1::time`] has to be the core's
//!   time, or the state cannot be used.
//! - **[`Sa1::set_main_uses`]** can say which memory the main processor uses, so that the SA-1
//!   waits for it. That rule is a guess (`timing.rs`). Without a call, the SA-1 never waits for it.
//!
//! # Character conversion of type 1, with the main processor's DMA
//!
//! There is nothing special to call. The SA-1's program writes $30 (or $B0) to DCNT. The main
//! processor writes SDA, CDMA and then $2235 and $2236, which starts it. [`Sa1::irq`] and bit 5 of
//! SFR say when the first tile is ready. Then the main processor's DMA reads from the same
//! addresses in banks $40-43 as the bitmap has, and **for each byte, the core calls [`Sa1::read`]
//! with its address and time,** as for any other read. Each call gives the next byte of a tile, for
//! as many as are asked for. The bytes depend on the address, so they do not have to be in order.
//! Any other read of these banks gets the same, until bit 7 of CDMA is written. `convert.rs` says
//! how each address becomes a tile.
//!
//! # Steps are whole, and neither processor sees the other's future
//!
//! The SA-1's processor runs whole steps: an instruction, or the sequence that enters an interrupt.
//! It starts one if it begins before the time to run to. So its own time, [`Sa1::processor_time`],
//! can be later than that, **by less than [`LONGEST_STEP`] (46 clocks).** The next calls run
//! nothing until they get there, so this does not add up. All else runs exactly up to the time, and
//! never past it. What this means:
//!
//! - **The main processor never sees anything early.** A write that is later than the time is held,
//!   and happens when the chip gets there. This is true for memory, messages, flags, the IRQ,
//!   vectors, and the start of a DMA. So the main processor sees every one of them at its exact
//!   clock. A write of SIC only clears interrupts that were raised before it, and never one that
//!   comes later.
//! - **The SA-1 can see the main processor's writes late, and never early.** The step that has
//!   begun when the main processor writes does not see the write, and the next one does. This is
//!   less than 46 clocks. An interrupt is taken after the step that samples it, so up to one more
//!   step later than on a chip that samples in the middle of a step. (The timer's and DMA's
//!   interrupts are sampled at their exact time.)
//! - **So every wait for the other one works.** There is one order of all accesses, with each
//!   processor's own ones in its program's order: the main processor's accesses and the SA-1's
//!   writes are at their clocks, and the SA-1's reads are at the start of their step, where its
//!   program reads before it writes. (Only JSL and `JSR (a,x)`, for their own last bytes, and what
//!   reads a vector read after they push. JSL and JSR get what they pushed, if it is there.) A
//!   program that waits for a flag, and then reads what was written before that flag, finds it. Two
//!   programs that each set their own flag and then read the other's cannot both miss them. Only a
//!   race inside one instruction, such as `TSB` on a byte that the other one also writes, is a
//!   little wider than on the chip. It is one there too.
//! - **How the time is cut into calls changes nothing,** and no state depends on it.
//!
//! # What costs nothing
//!
//! In reset, with the wait bit and after STP, the processor does nothing until the main processor
//! writes $2200. WAI passes at once, up to its next timer or DMA interrupt, or the time to run to.
//! Its DMA, conversion and timer go on.
//!
//! **A loop of the program that waits for something** in memory or in CFR is found after two rounds
//! (`waiting.rs`). Its other rounds are passed at once. Until [`Sa1::waits`] ends, nothing that the main
//! processor can see is different, so the core does not have to call [`Sa1::run_to`]: it reads with
//! [`Sa1::peek`]. Writes and vectors need their own call as always. When something else changes BW-RAM,
//! such as a battery's save, call [`Sa1::forget`] first.
//!
//! # What it rests on
//!
//! - **fullsnes** (<https://problemkaputt.de/fullsnes.htm>), the sections "SNES Cart SA-1 ...".
//!   It marks much as unknown. What is ours is called a guess, at the top of each module.
//! - **The Super Famicom Development Wiki** ("the wiki"): "SA-1"
//!   (<https://wiki.superfamicom.org/sa-1>) and "SA-1 Registers"
//!   (<https://wiki.superfamicom.org/sa-1-registers>).
//! - **The SNESdev Wiki:** "SA-1 Pinout" (<https://snes.nesdev.org/wiki/SA-1_Pinout>), "Tiles"
//!   (<https://snes.nesdev.org/wiki/Tiles>) and "ROM header"
//!   (<https://snes.nesdev.org/wiki/ROM_header>).
//!
//! **Gaps:** VC ($230E), the chip's version, is 0 here, as no document has its value. $2261 and
//! $2262, which games write, do nothing, as no document says what they are.
//!
//! These are guesses too: what has no documented value when the console is turned on is 0,
//! and stays in a reset. A register that the other processor has reads as one that is not there.
#![forbid(unsafe_code)]

mod bits;
mod chip;
mod convert;
mod dma;
mod map;
mod math;
mod signals;
mod timer;
mod timing;
mod waiting;

use forge_state::{StateIo, Stateful};
use snes_65816::{Cpu, Next};

use chip::{Chip, Held, Side};
use map::{Area, Low, Map};
use signals::{Signals, main};
use timing::Costs;
use waiting::Waiting;

pub use timing::Uses;

/// A time that does not come.
const NEVER: u64 = u64::MAX;

/// The SA-1's version.
const VERSION: u8 = 0;

/// The longest step of the SA-1's processor, in clocks. It can be ahead by less than this.
pub const LONGEST_STEP: u64 = timing::LONGEST;

/// Which console the cartridge is for, which the board tells the chip. It only changes how many
/// lines the timer has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Region {
    /// 262 lines.
    #[default]
    Ntsc,
    /// 312 lines.
    Pal,
}

/// An SA-1, without its ROM and BW-RAM. Two that are equal do the same next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sa1 {
    cpu: Cpu,
    chip: Chip,
    /// It is no part of a comparison.
    waiting: Waiting,
}

impl Stateful for Sa1 {
    /// All of the chip but for the region, which has to be the same. It is a section of its own.
    /// After it has failed, another state has to be loaded.
    ///
    /// All times fit [`Sa1::time`], so that it never has much to catch up with. **Call
    /// [`Sa1::run_to`] before saving, and compare [`Sa1::time`] with the core's after loading.**
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"SA1 ", 1, |io, _| {
            let Self { cpu, chip, waiting } = self;
            cpu.state(io);
            chip.state(io);
            if io.loading() {
                waiting.forget();
            }
            if io.loading() && io.failed().is_none() && !chip.loaded(cpu) {
                io.fail("the SA-1 has values that it cannot have");
            }
        });
    }
}

impl Sa1 {
    /// A chip in a console that was just turned on, at clock 0. Its processor is in reset until the
    /// main processor writes $2200.
    #[must_use]
    pub fn new(region: Region) -> Self {
        let uses = Uses::default();
        let chip = Chip {
            now: 0,
            clock: 0,
            held: Held::EMPTY,
            main_uses: uses,
            costs: Costs::new(uses, uses),
            i_ram: [0; 0x800],
            map: Map::RESET,
            signals: Signals::POWER_ON,
            timer: timer::Timer::new(region),
            dma: dma::Dma::POWER_ON,
            math: math::Math::POWER_ON,
            bits: bits::Bits::default(),
        };
        Self { cpu: Cpu::new(), chip, waiting: Waiting::new() }
    }

    /// The console's reset, at a time up to which the chip has run. Call [`Sa1::run_to`] first.
    /// Memory stays. A step that has begun is lost, with its writes that are after this time.
    pub fn reset(&mut self, clock: u64) {
        let chip = &mut self.chip;
        chip.now = chip.now.max(clock);
        chip.clock = chip.now;
        chip.held = Held::EMPTY;
        chip.map = Map::RESET;
        chip.signals.reset();
        chip.timer.reset(chip.now);
        chip.dma.reset();
        chip.math.reset();
        chip.find_costs();
        self.waiting.forget();
    }

    /// Runs up to a time. Only the processor can be ahead then, by less than [`LONGEST_STEP`], and
    /// nothing of that can be seen. An earlier time than before does nothing.
    pub fn run_to(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        if clock > self.chip.now {
            self.run::<true>(clock, rom, ram);
        }
    }

    /// Runs up to a time, and passes waits or not.
    fn run<const PASS: bool>(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        let Self { cpu, chip, waiting } = self;
        let mut side = Side { chip, rom, ram, direct: 0, changed: false };
        // Only the main processor can stop it or let it run, and that is never during a call.
        if side.chip.signals.runs() {
            waiting.pass(side.chip, clock);
            while side.chip.clock < clock {
                side.direct = clock + 1;
                if side.chip.is_unsettled() {
                    waiting.changed = true;
                    let start = side.chip.clock;
                    side.chip.settle(start, rom, side.ram);
                    if side.chip.dma.writes_by_itself() {
                        side.direct = 0;
                    }
                }
                // All that is due up to the processor's time was done, so the end is later.
                if let Some(end) = side.chip.dma.stops_until() {
                    debug_assert!(end > side.chip.clock);
                    side.chip.clock = end.min(clock);
                    continue;
                }
                match cpu.next {
                    Next::Stopped => break,
                    Next::Wait if PASS => {
                        side.pass_wait(clock);
                        if side.chip.clock >= clock {
                            break;
                        }
                    }
                    _ => {}
                }
                let before = cpu.location();
                cpu.step(&mut side);
                if PASS && cpu.location() <= before {
                    waiting.changed |= std::mem::take(&mut side.changed);
                    waiting.went_back(cpu, &mut side, clock);
                }
            }
        }
        // Its flag is set now.
        waiting.changed |= side.changed || side.chip.timer.at <= clock;
        side.chip.settle(clock, rom, side.ram);
        side.chip.now = clock;
    }

    /// The main processor reads a byte. [`None`] is open bus.
    pub fn read(&mut self, address: u32, clock: u64, rom: &[u8], ram: &mut [u8]) -> Option<u8> {
        let area = map::area(address);
        if area == Area::Rom {
            let value = self.vector(address, clock, rom, ram);
            return value.or_else(|| self.rom_byte(address, rom));
        }
        self.run_to(clock, rom, ram);
        if area == Area::BwRam
            && let Some(value) = self.chip.read_tiles(address, ram)
        {
            return Some(value);
        }
        self.peek(address, rom, ram)
    }

    fn rom_byte(&self, address: u32, rom: &[u8]) -> Option<u8> {
        rom.get(self.rom_address(address, rom.len())?).copied()
    }

    /// The time up to which [`Sa1::waits`] is true (inclusive). `0` if it does not wait.
    #[inline]
    #[must_use]
    pub fn waits_until(&self) -> u64 {
        let until = self.waiting.until();
        if until != 0 {
            return until;
        }
        if self.chip.is_unsettled()
            || self.chip.dma.conversion.is_some()
            || self.chip.dma.stops_until().is_some()
        {
            return 0;
        }
        if !self.chip.signals.runs() || self.cpu.next == Next::Stopped {
            return NEVER;
        }
        if self.cpu.next == Next::Wait {
            let wakes = self.chip.wakes();
            if wakes > self.chip.now {
                return wakes - 1;
            }
        }
        0
    }

    /// Whether the program waits until this time or a later one, so that nothing is different until then for the
    /// main processor. It only has to run for a write or a vector. [`Sa1::peek`] is what
    /// [`Sa1::read`] would give.
    #[inline]
    #[must_use]
    pub fn waits(&self, clock: u64) -> bool {
        clock <= self.waits_until()
    }

    /// What [`Sa1::read`] gives as the chip is now, when there is no conversion. It has run up to that
    /// time, or [it waits](Sa1::waits) until then.
    #[must_use]
    pub fn peek(&self, address: u32, rom: &[u8], ram: &[u8]) -> Option<u8> {
        let at = match map::area(address) {
            Area::Rom => {
                let replaced = self.chip.signals.main_vector(address);
                return replaced.or_else(|| self.rom_byte(address, rom));
            }
            Area::BwRam => address,
            Area::Low(low) => match map::low(low) {
                Low::Window => self.chip.map.main_window(low),
                Low::IRam => return Some(self.chip.i_ram[usize::from(low & 0x7FF)]),
                Low::Register if low == 0x2300 => return Some(self.chip.signals.read_main_flags()),
                Low::Register if low == 0x230E => return Some(VERSION),
                _ => return None,
            },
            _ => return None,
        };
        map::in_ram(at, ram.len()).map(|at| ram[at])
    }

    /// The main processor writes a byte.
    pub fn write(&mut self, address: u32, value: u8, clock: u64, rom: &[u8], ram: &mut [u8]) {
        let at = match map::area(address) {
            Area::BwRam => address,
            Area::Low(low) => match map::low(low) {
                Low::Window => self.chip.map.main_window(low),
                Low::IRam => {
                    self.run_to(clock, rom, ram);
                    self.waiting.forget();
                    let at = low & 0x7FF;
                    if map::can_write_i_ram(self.chip.map.main_writes_i_ram, at.into()) {
                        self.chip.i_ram[usize::from(at)] = value;
                    }
                    return;
                }
                Low::Register => {
                    self.run_to(clock, rom, ram);
                    self.waiting.forget();
                    if low == 0x2200 {
                        self.write_control(value);
                    } else {
                        self.chip.write_main(low, value, self.chip.now);
                    }
                    return;
                }
                _ => return,
            },
            _ => return,
        };
        self.run_to(clock, rom, ram);
        self.waiting.forget();
        if self.chip.map.can_write_bw_ram(at)
            && let Some(at) = map::in_ram(at, ram.len())
        {
            ram[at] = value;
        }
    }

    /// Writes CCNT.
    fn write_control(&mut self, value: u8) {
        let chip = &mut self.chip;
        let ran = chip.signals.runs();
        if chip.signals.write_control(value) {
            self.cpu.reset();
        }
        if !ran && chip.signals.runs() {
            chip.clock = chip.clock.max(Signals::start_time(chip.now));
        }
    }

    /// Reads a byte of one of the main processor's vectors, at any address. [`None`] if it is not
    /// replaced now, so that it is read as always. It only catches up for an address
    /// that can be replaced.
    pub fn vector(&mut self, address: u32, clock: u64, rom: &[u8], ram: &mut [u8]) -> Option<u8> {
        if !matches!(address & 0xFF_FFFE, 0xFFEA | 0xFFEE) {
            return None;
        }
        self.run_to(clock, rom, ram);
        self.chip.signals.main_vector(address)
    }

    /// Where an address of either processor is in a ROM of this size, if it is ROM. Both see the
    /// same.
    #[must_use]
    pub fn rom_address(&self, address: u32, size: usize) -> Option<usize> {
        match map::area(address) {
            Area::Rom => map::in_rom(self.chip.map.rom(address), size),
            _ => None,
        }
    }

    /// Something else has changed the RAM: [`Sa1::waits`] cannot count on it.
    pub fn forget(&mut self) {
        self.waiting.forget();
    }

    /// CXB, DXB, EXB and FXB, which only the main processor writes. No other register changes
    /// [`Sa1::rom_address`].
    #[must_use]
    pub fn rom_blocks(&self) -> [u8; 4] {
        self.chip.map.blocks
    }

    /// Says which memory in the cartridge the main processor uses from a time on, until the next
    /// call. This only changes how long the SA-1's accesses take.
    pub fn set_main_uses(&mut self, uses: Uses, clock: u64, rom: &[u8], ram: &mut [u8]) {
        if uses != self.chip.main_uses {
            self.run_to(clock, rom, ram);
            self.waiting.forget();
            self.chip.main_uses = uses;
            self.chip.find_costs();
        }
    }

    /// Whether the main processor's IRQ line is active, at [`Sa1::time`].
    #[must_use]
    pub fn irq(&self) -> bool {
        self.chip.signals.main_irq()
    }

    /// The first time at which the main processor could see something by itself, which is only that
    /// [`Sa1::irq`] becomes true. It can be too early, and never too late. It is always after
    /// [`Sa1::time`]. [`None`] if it cannot happen before the next call that writes, or because it
    /// is true already.
    ///
    /// While the SA-1's program runs and SIE enables its interrupt, this is only its next step, as
    /// any step could be the write. While the program waits or is stopped, it is much later, or
    /// none.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        if self.irq() {
            return None;
        }
        let enabled = self.chip.signals.main_enabled;
        let mut next = NEVER;
        if enabled & main::IRQS != 0 {
            let write = self.chip.next_write(&self.cpu, self.waiting.until());
            if enabled & main::IRQ != 0 {
                next = write.min(self.chip.held_register(Some(0x2209)));
            }
            if enabled & main::CONVERSION != 0 {
                let ready = self.chip.dma.conversion.as_ref().map_or(NEVER, |it| it.ready);
                let start = write.min(self.chip.held_register(None));
                next = next.min(ready).min(start.saturating_add(convert::FIRST_TILE));
            }
        }
        (next != NEVER).then_some(next)
    }

    /// The time up to which it has run.
    #[must_use]
    pub fn time(&self) -> u64 {
        self.chip.now
    }

    /// When the next step of the SA-1's processor begins. This is less than [`LONGEST_STEP`] after
    /// [`Sa1::time`], or, right after a stop has ended, at its next cycle. It means nothing while
    /// the processor is stopped.
    #[must_use]
    pub fn processor_time(&self) -> u64 {
        self.chip.clock
    }

    /// The SA-1's processor, for tests and tools.
    #[must_use]
    pub fn processor(&self) -> &Cpu {
        &self.cpu
    }

    /// I-RAM, as it is at [`Sa1::time`]. A cartridge's battery can keep it. That is up to the
    /// board, and fullsnes does not know which boards do so.
    #[must_use]
    pub fn i_ram(&self) -> &[u8] {
        &self.chip.i_ram
    }

    /// Puts back what a battery kept, and says whether it fits. This is for a console that was
    /// just turned on.
    pub fn load_i_ram(&mut self, kept: &[u8]) -> bool {
        let fits = kept.len() == self.chip.i_ram.len();
        if fits {
            self.waiting.forget();
            self.chip.i_ram.copy_from_slice(kept);
        }
        fits
    }
}

#[cfg(test)]
mod tests;
