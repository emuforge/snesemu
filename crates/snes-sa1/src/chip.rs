//! Everything but the SA-1's processor, what that processor is connected to ([`Side`]), and the
//! order of what happens.
//!
//! # Instructions are whole, and time is not
//!
//! A step of the processor can go past the time up to which the chip has to run. **Nothing that it
//! does after that time can be seen before it happens:**
//!
//! - **Its writes after that time are held ([`Held`]),** and done when the chip runs up to them,
//!   each at its own time. While DMA writes to memory by itself, all of them are held, so that they
//!   come in the right order with it. Writes to registers always are.
//! - **Its reads of memory see what there is when it starts, and what it wrote itself.** The flags
//!   and counters that only depend on time are as at the time of the read.
//!
//! So what a step does depends only on what there was when it started, and not on how far the chip
//! has to run. Running in other pieces cannot change anything.

use forge_state::{state_enum, state_struct};
use snes_65816::{Bus, Cpu, Interrupts};

use crate::NEVER;
use crate::bits::Bits;
use crate::dma::Dma;
use crate::map::{self, Area, Low, Map};
use crate::math::Math;
use crate::signals::{Signals, own};
use crate::timer::Timer;
use crate::timing::{CYCLE, Costs, FIRST_WRITE, LONGEST, Uses};

/// Times are below this, so that no sum of them is too large. It is 100 years.
const LAST: u64 = 1 << 56;

/// The most writes of one step: BRK, COP and interrupts push four bytes.
const MOST_WRITES: usize = 4;

/// Where a write goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    IRam,
    BwRam,
    Register,
}
state_enum!(Place { IRam, BwRam, Register });

/// A write that is allowed, and has its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Write {
    time: u64,
    place: Place,
    at: u32,
    /// Which bits it changes.
    mask: u8,
    value: u8,
}
state_struct!(Write { time, place, at, mask, value });

/// The writes that still have to happen, in their order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    /// Those after the first `count` are [`Held::NONE`], so that they compare as equal.
    writes: [Write; MOST_WRITES],
    count: usize,
}
state_struct!(Held { writes, count });

impl Held {
    /// Whether they can be like this: they were loaded. They come in their order, after the time of
    /// the state and not after the end of the step that makes them. Their places are safe.
    fn is_sane(&self, now: u64, end: u64) -> bool {
        let Some((held, others)) = self.writes.split_at_checked(self.count) else { return false };
        held.is_sorted_by_key(|write| write.time)
            && held.iter().all(|write| now < write.time && write.time <= end)
            && others.iter().all(|write| *write == Self::NONE)
    }

    const NONE: Write = Write { time: 0, place: Place::IRam, at: 0, mask: 0, value: 0 };
    pub(crate) const EMPTY: Self = Self { writes: [Self::NONE; MOST_WRITES], count: 0 };

    #[inline(always)]
    fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn iter(&self) -> std::slice::Iter<'_, Write> {
        self.writes[..self.count].iter()
    }

    /// Takes the first one, if its time has come.
    fn take(&mut self, clock: u64) -> Option<Write> {
        let first = self.iter().next().copied().filter(|first| first.time <= clock)?;
        self.writes[0] = Self::NONE;
        self.writes.rotate_left(1);
        self.count -= 1;
        Some(first)
    }

    /// What a byte in memory is once they are done.
    #[cold]
    #[inline(never)]
    fn change(&self, place: Place, at: u32, value: u8) -> u8 {
        let there = self.iter().filter(|write| write.place == place && write.at == at);
        there.fold(value, |value, write| value & !write.mask | write.value & write.mask)
    }
}

/// All state but the processor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chip {
    /// The time up to which everything was done that others can see.
    pub now: u64,
    /// When the processor's next step begins. It stays behind while the processor is stopped.
    pub clock: u64,
    pub held: Held,
    pub main_uses: Uses,
    /// Follows from `main_uses` and `dma`.
    pub costs: Costs,
    pub i_ram: [u8; 0x800],
    pub map: Map,
    pub signals: Signals,
    pub timer: Timer,
    pub dma: Dma,
    pub math: Math,
    pub bits: Bits,
}
// `costs` follows from the others: `Chip::loaded`.
state_struct!(Chip {
    now,
    clock,
    held,
    main_uses,
    i_ram,
    map,
    signals,
    timer,
    dma,
    math,
    bits,
} skip { costs });

impl Chip {
    /// Finds what is not in a state, and says whether the rest can be.
    pub(crate) fn loaded(&mut self, cpu: &Cpu) -> bool {
        self.find_costs();
        self.map.page = map::PageCache::NONE;
        // A processor that does not run stays behind, and goes on from now.
        let runs = self.signals.runs() && cpu.next != snes_65816::Next::Stopped;
        let now = self.now;
        now < LAST
            && self.clock < now + LONGEST
            && (self.clock >= now || !runs)
            && self.held.is_sane(now, self.clock)
            && self.signals.is_sane()
            && self.timer.loaded(now)
            && self.dma.is_sane(now)
            && self.math.is_sane(now)
            && self.bits.is_sane()
    }

    /// CFR's flags at a time that is not before `now`. Flags that a write still has to clear are
    /// set.
    #[inline(always)]
    fn flags_at(&self, clock: u64) -> u8 {
        let mut flags = self.signals.flags;
        if self.timer.at <= clock {
            flags |= own::TIMER;
        }
        if self.dma.end() <= clock {
            flags |= own::DMA;
        }
        flags
    }

    /// CFR's flags and CIE at the processor's time, also after held writes.
    #[inline(always)]
    fn flags_now(&self) -> (u8, u8) {
        let both = (self.flags_at(self.clock), self.signals.enabled);
        if self.held.is_empty() { both } else { self.flags_after_held(both) }
    }

    #[cold]
    #[inline(never)]
    fn flags_after_held(&self, both: (u8, u8)) -> (u8, u8) {
        self.held.iter().filter(|write| write.place == Place::Register).fold(
            both,
            |(flags, enabled), write| match write.at {
                0x220A => (flags, write.value),
                0x220B => (flags & !write.value, enabled),
                _ => (flags, enabled),
            },
        )
    }

    /// Whether the processor has an IRQ now.
    #[inline(always)]
    fn irq(&self) -> bool {
        let (flags, enabled) = self.flags_now();
        flags & enabled & own::IRQS != 0
    }

    /// The first time at which WAI can end by itself. It may have passed.
    pub(crate) fn wakes(&self) -> u64 {
        if self.signals.nmi_latch || self.irq() {
            return self.clock;
        }
        let when = |bit, time| if self.signals.enabled & bit != 0 { time } else { NEVER };
        when(own::TIMER, self.timer.at).min(when(own::DMA, self.dma.end()))
    }

    /// A time before which the SA-1's program makes no new write by itself. Held ones do not count.
    /// `waits` is until when it is known to wait.
    pub(crate) fn next_write(&self, cpu: &Cpu, waits: u64) -> u64 {
        let wakes = match cpu.next {
            _ if !self.signals.runs() => NEVER,
            snes_65816::Next::Stopped => NEVER,
            snes_65816::Next::Wait => self.wakes(),
            _ => waits,
        };
        wakes.max(self.clock).saturating_add(FIRST_WRITE)
    }

    /// The times of the held writes to a register, or to any register.
    pub(crate) fn held_register(&self, register: Option<u32>) -> u64 {
        let mut writes = self.held.iter().filter(|write| write.place == Place::Register);
        writes.find(|write| register.is_none_or(|it| it == write.at)).map_or(NEVER, |it| it.time)
    }

    /// Does what the hardware does by itself up to a time.
    fn advance(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        self.move_bytes(clock, rom, ram);
        self.make_first_tile(clock, ram);
        if self.timer.at <= clock {
            self.signals.flags |= own::TIMER;
            self.timer.find(clock);
        }
    }

    /// Does everything up to a time, and held writes in their order with it.
    pub(crate) fn settle(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        while let Some(write) = self.held.take(clock) {
            self.advance(write.time, rom, ram);
            self.perform(write, ram);
        }
        self.advance(clock, rom, ram);
    }

    /// Whether [`Chip::settle`] has to be called before a step.
    #[inline(always)]
    pub(crate) fn is_unsettled(&self) -> bool {
        !self.held.is_empty() || self.dma.writes_by_itself()
    }

    #[inline(always)]
    fn perform(&mut self, write: Write, ram: &mut [u8]) {
        let Write { time, place, at, mask, value } = write;
        let byte = match place {
            Place::IRam => &mut self.i_ram[at as usize % 0x800],
            Place::BwRam => match ram.get_mut(at as usize) {
                Some(byte) => byte,
                None => return,
            },
            Place::Register => return self.write_own(at as u16, value, time),
        };
        *byte = *byte & !mask | value & mask;
    }

    /// Writes a register that the SA-1 can write. All that came before was done.
    fn write_own(&mut self, register: u16, value: u8, clock: u64) {
        match register {
            0x2209 => self.signals.write_main_control(value),
            0x220A => self.signals.write_enabled(value),
            0x220B => self.signals.clear(value),
            0x220C..=0x220F => self.signals.write_main_vector(register, value),
            0x2210 => self.timer.write_control(value, clock),
            0x2211 => self.timer.restart(clock),
            0x2212..=0x2215 => self.timer.write_count(register, value, clock),
            0x2225 => self.map.window = value,
            0x2227 => self.map.writes_bw_ram = value,
            0x222A => self.map.writes_i_ram = value,
            0x2230..=0x2239 => self.write_dma(register, value, clock),
            0x223F => self.map.format = value,
            0x2240..=0x224F => self.write_dot(register, value),
            0x2250..=0x2254 => self.math.write(register, value, clock),
            0x2258..=0x225B => self.bits.write(register, value),
            _ => {}
        }
    }

    /// Writes a register that the main processor can write, but not $2200. All that came before
    /// was done.
    pub(crate) fn write_main(&mut self, register: u16, value: u8, clock: u64) {
        match register {
            0x2201 => self.signals.main_enabled = value,
            0x2202 => self.signals.main_flags &= !value,
            0x2203..=0x2208 => self.signals.write_vector(register, value),
            0x2220..=0x2223 => {
                self.map.blocks[usize::from(register & 3)] = value;
                self.map.page = map::PageCache::NONE;
            }
            0x2224 => self.map.main_window = value,
            0x2226 => self.map.main_writes_bw_ram = value,
            0x2228 => self.map.protected = value,
            0x2229 => self.map.main_writes_i_ram = value,
            0x2231..=0x2237 => self.write_dma(register, value, clock),
            _ => {}
        }
    }
}

/// What the SA-1's processor is connected to, while it runs.
pub(crate) struct Side<'a> {
    pub chip: &'a mut Chip,
    pub rom: &'a [u8],
    pub ram: &'a mut [u8],
    /// Writes to memory before this time are done at once. It is 0 when all have to be held.
    pub direct: u64,
    /// Whether the program wrote something, or used what can be different the next time
    /// ([`crate::waiting`]).
    pub changed: bool,
}

impl Side<'_> {
    /// Passes the cycles of WAI in which nothing can wake the processor, up to a time.
    pub(crate) fn pass_wait(&mut self, clock: u64) {
        let wait = self.chip.wakes().min(clock).saturating_sub(self.chip.clock);
        self.chip.clock += wait.next_multiple_of(CYCLE);
    }

    #[inline(always)]
    fn read_i_ram(&mut self, address: u16) -> u8 {
        self.chip.clock += self.chip.costs.i_ram;
        let at = address & 0x7FF;
        let value = self.chip.i_ram[usize::from(at)];
        if self.chip.held.is_empty() {
            return value;
        }
        self.chip.held.change(Place::IRam, at.into(), value)
    }

    #[inline(always)]
    fn read_bw_ram(&mut self, at: u32) -> u8 {
        self.chip.clock += self.chip.costs.bw_ram;
        let Some(at) = map::in_ram(at, self.ram.len()) else { return 0 };
        let value = self.ram[at];
        if self.chip.held.is_empty() {
            return value;
        }
        self.chip.held.change(Place::BwRam, at as u32, value)
    }

    /// The dot is in the lowest bits. That the others are 0 is a guess: fullsnes asks whether they
    /// can be read at all.
    fn read_bitmap(&mut self, address: u32) -> u8 {
        let dot = self.chip.map.dot(address);
        self.read_bw_ram(dot.byte) >> dot.shift & dot.mask
    }

    /// The rest of the lower halves, with the main processor's registers. That what has nothing is
    /// 0 is a guess.
    #[inline(never)]
    fn read_rest(&mut self, address: u32) -> u8 {
        match map::area(address) {
            Area::BwRam => self.read_bw_ram(address),
            Area::Bitmap => self.read_bitmap(address),
            Area::Low(address) => match map::low(address) {
                Low::Window => match self.chip.map.window(address) {
                    (at, false) => self.read_bw_ram(at),
                    (at, true) => self.read_bitmap(at),
                },
                Low::Register => self.read_register(address),
                _ => {
                    self.chip.clock += CYCLE;
                    0
                }
            },
            Area::Rom | Area::Nothing => {
                self.chip.clock += CYCLE;
                0
            }
        }
    }

    fn read_register(&mut self, register: u16) -> u8 {
        self.chip.clock += CYCLE;
        let clock = self.chip.clock;
        self.changed |= matches!(register, 0x2302..=0x230D);
        match register {
            0x2301 => self.chip.signals.read_flags(self.chip.flags_now().0),
            0x2302..=0x2305 => self.chip.timer.read(register, clock),
            0x2306..=0x230B => self.chip.math.read(register, clock),
            0x230C | 0x230D => self.chip.bits.read(register, self.rom),
            _ => 0,
        }
    }

    #[inline(always)]
    fn write_i_ram(&mut self, address: u16, value: u8) {
        self.chip.clock += self.chip.costs.i_ram;
        let at = u32::from(address & 0x7FF);
        if map::can_write_i_ram(self.chip.map.writes_i_ram, at) {
            self.put(Place::IRam, at, 0xFF, value);
        }
    }

    #[inline]
    fn write_bw_ram(&mut self, at: u32, mask: u8, value: u8) {
        self.chip.clock += self.chip.costs.bw_ram;
        if self.chip.map.can_write_bw_ram(at)
            && let Some(at) = map::in_ram(at, self.ram.len())
        {
            self.put(Place::BwRam, at as u32, mask, value);
        }
    }

    fn write_bitmap(&mut self, address: u32, value: u8) {
        let dot = self.chip.map.dot(address);
        self.write_bw_ram(dot.byte, dot.mask << dot.shift, value << dot.shift);
    }

    #[inline(never)]
    fn write_rest(&mut self, address: u32, value: u8) {
        match map::area(address) {
            Area::BwRam => self.write_bw_ram(address, 0xFF, value),
            Area::Bitmap => self.write_bitmap(address, value),
            Area::Low(address) => match map::low(address) {
                Low::Window => match self.chip.map.window(address) {
                    (at, false) => self.write_bw_ram(at, 0xFF, value),
                    (at, true) => self.write_bitmap(at, value),
                },
                Low::Register => {
                    self.chip.clock += CYCLE;
                    self.direct = 0;
                    self.put(Place::Register, address.into(), 0xFF, value);
                }
                _ => self.chip.clock += CYCLE,
            },
            Area::Rom => self.chip.clock += self.chip.costs.rom,
            Area::Nothing => self.chip.clock += CYCLE,
        }
    }

    /// Does a write now, or holds it. After one that is held, all others of the same step are too.
    #[inline(always)]
    fn put(&mut self, place: Place, at: u32, mask: u8, value: u8) {
        self.changed = true;
        let write = Write { time: self.chip.clock, place, at, mask, value };
        if write.time < self.direct {
            self.chip.perform(write, self.ram);
        } else {
            self.hold(write);
        }
    }

    #[inline(never)]
    fn hold(&mut self, write: Write) {
        self.direct = 0;
        let held = &mut self.chip.held;
        debug_assert!(held.count < MOST_WRITES, "no step writes more than four bytes");
        if let Some(next) = held.writes.get_mut(held.count) {
            *next = write;
            held.count += 1;
        }
    }
}

impl Bus for Side<'_> {
    #[inline(always)]
    fn read(&mut self, address: u32) -> u8 {
        if address >= 0xC0_0000 || address & 0x40_8000 == 0x8000 {
            self.chip.clock += self.chip.costs.rom;
            self.chip.map.read_rom(address, self.rom)
        } else {
            let low = address & 0x40_F800;
            if low == 0 || low == 0x3000 {
                self.read_i_ram(address as u16)
            } else {
                self.read_rest(address)
            }
        }
    }

    #[inline(always)]
    fn read_program(&mut self, low: u32, high: u32) -> u16 {
        if low & 0xFFF != 0xFFF
            && (low >= 0xC0_0000 || low & 0x40_8000 == 0x8000)
            && let Some(word) = self.chip.map.read_rom_word(low, self.rom)
        {
            self.chip.clock += self.chip.costs.rom * 2;
            return word;
        }
        u16::from_le_bytes([self.read(low), self.read(high)])
    }

    /// The vectors that registers replace. That reading them takes one cycle is a guess.
    fn read_vector(&mut self, address: u32) -> u8 {
        match self.chip.signals.vector(address) {
            Some(value) => {
                self.chip.clock += CYCLE;
                value
            }
            None => self.read(address),
        }
    }

    #[inline(always)]
    fn write(&mut self, address: u32, value: u8) {
        let low = address & 0x40_F800;
        if low == 0 || low == 0x3000 {
            self.write_i_ram(address as u16, value);
        } else {
            self.write_rest(address, value);
        }
    }

    #[inline(always)]
    fn idle(&mut self) {
        self.chip.clock += CYCLE;
    }

    #[inline(always)]
    fn interrupts(&mut self) -> Interrupts {
        Interrupts { nmi: self.chip.signals.nmi_latch, irq: self.chip.irq() }
    }

    fn acknowledge_nmi(&mut self) {
        self.changed = true;
        self.chip.signals.nmi_latch = false;
    }
}
