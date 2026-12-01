//! What the chip does over time: running the program, loading the cache, DMA and accesses to the
//! cartridge, with the cache's halves and being suspended.

use crate::cpu::PAGE;
use crate::{Cx4, RAM_SIZE, timing};

/// The bytes in a page.
pub(crate) const PAGE_BYTES: u32 = 0x200;

/// What the core lends for a call.
pub(crate) struct Cartridge<'a> {
    pub rom: &'a [u8],
    pub ram: &'a mut [u8],
}

impl Cartridge<'_> {
    fn rom(&self, at: usize) -> u8 {
        rom_byte(self.rom, at)
    }

    fn ram(&self, at: usize) -> u8 {
        ram_byte(self.ram, at)
    }

    pub fn set_ram(&mut self, at: usize, value: u8) {
        if let Some(at) = at.checked_rem(self.ram.len()) {
            self.ram[at] = value;
        }
    }

    /// What the program reads: the ROM or the RAM, and 0 elsewhere.
    fn read(&self, address: u32) -> u8 {
        match Place::of(address) {
            Place::Rom(at) => self.rom(at),
            Place::Ram(at) => self.ram(at),
            Place::Chip(_) | Place::Nothing => 0,
        }
    }
}

/// A byte of the ROM, or 0 if there is none.
pub(crate) fn rom_byte(rom: &[u8], at: usize) -> u8 {
    rom.get(at).or_else(|| rom.get(repeated(at, rom.len()))).copied().unwrap_or(0)
}

/// A byte of the cartridge's RAM, which repeats, or 0 if there is none.
pub(crate) fn ram_byte(ram: &[u8], at: usize) -> u8 {
    at.checked_rem(ram.len()).map_or(0, |at| ram[at])
}

/// Where an address is in a ROM whose size may be no power of two: the larger part is first, and
/// the rest repeats until it is as large. This is the core's rule for all cartridges. It is 0 for
/// an empty ROM.
pub(crate) fn repeated(mut at: usize, mut size: usize) -> usize {
    let mut start = 0;
    while size > 0 {
        let whole = size.next_power_of_two();
        at %= whole;
        if whole == size || at < whole / 2 {
            return start + at;
        }
        start += whole / 2;
        at -= whole / 2;
        size -= whole / 2;
    }
    start
}

/// What an address is, for the chip and for the main processor. This is the LoROM map (ikari_01,
/// "Memory map" and 2018-09-09).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// The ROM: 2 MB, and the same again from bank $80.
    Rom(usize),
    /// The cartridge's RAM: 256 KB.
    Ram(usize),
    /// The chip's RAM.
    Chip(usize),
    Nothing,
}

impl Place {
    pub fn of(address: u32) -> Self {
        let (bank, low) = ((address >> 16 & 0xFF) as usize, (address & 0xFFFF) as usize);
        match (bank, low) {
            (0x00..=0x3F | 0x80..=0xBF, 0x8000..) => Self::Rom((bank & 0x3F) << 15 | low & 0x7FFF),
            (0x00..=0x3F | 0x80..=0xBF, 0x6000..=0x6BFF | 0x7000..=0x7BFF) => {
                Self::Chip(low & 0xFFF)
            }
            (0x70..=0x77, 0x0000..=0x7FFF) => Self::Ram((bank & 7) << 15 | low),
            _ => Self::Nothing,
        }
    }
}

/// One half of the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Half {
    /// The instructions.
    pub words: [u16; 256],
    /// Where on the bus they were loaded from, if all of them were.
    pub from: Option<u32>,
}

impl Default for Half {
    fn default() -> Self {
        Self { words: [0; 256], from: None }
    }
}

/// What the chip is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Work {
    /// Nothing.
    #[default]
    Idle,
    /// It runs the program.
    Run,
    /// It loads a half of the cache.
    Load {
        /// Which half.
        half: u8,
        /// Where the page is on the bus.
        from: u32,
        /// How many bytes were loaded.
        done: u16,
        /// Whether the program goes on when all are.
        runs: bool,
    },
    /// It copies bytes.
    Dma {
        /// Where the next byte is.
        from: u32,
        /// Where it goes.
        to: u32,
        /// How many are left.
        left: u16,
    },
    /// A DMA used an address that it cannot. It stays busy until $7F53 is written.
    Stuck,
}

/// An access of the program to the cartridge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// The address on the bus, as it was when the access began.
    pub address: u32,
    /// The byte to write. None is a read.
    pub write: Option<u8>,
    /// The cycle in which the byte is read or written. The main processor has the bus again after
    /// its start.
    pub ready: u64,
}

/// That the chip is suspended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Suspension {
    /// The first cycle of it.
    pub since: u64,
    /// The cycle in which the chip goes on, which is `u64::MAX` if only $7F5D ends it.
    pub until: u64,
}

impl Cx4 {
    /// Does everything that begins before a time (see the crate's documentation). A time before the
    /// last one does nothing.
    pub fn run_to(&mut self, clock: u64, rom: &[u8], ram: &mut [u8]) {
        if self.suspension.is_some() || !self.is_quiet() {
            self.run_before(self.rate.cycle(clock), &mut Cartridge { rom, ram });
        }
    }

    /// Does everything that begins before a cycle.
    fn run_before(&mut self, end: u64, cartridge: &mut Cartridge) {
        if let Some(suspension) = self.suspension {
            if suspension.until >= end {
                return;
            }
            self.resume(suspension.until);
        }
        while self.now < end {
            if self.access.is_some_and(|access| access.ready <= self.now) {
                self.finish_access(cartridge);
            }
            match self.work {
                Work::Idle | Work::Stuck => break,
                Work::Run => self.step(cartridge),
                Work::Load { half, from, done, runs } => {
                    self.load(half, from, done, runs, end, cartridge);
                }
                Work::Dma { from, to, left } => self.dma(from, to, left, end, cartridge),
            }
        }
        // The next part of the work comes after it, or there is none.
        if self.access.is_some_and(|access| access.ready < end) {
            self.finish_access(cartridge);
        }
    }

    /// Ends the access. A byte that is read goes to MBR.
    pub(crate) fn finish_access(&mut self, cartridge: &mut Cartridge) {
        let Some(access) = self.access.take() else { return };
        match (access.write, Place::of(access.address)) {
            (None, _) => self.cpu.mbr = cartridge.read(access.address),
            (Some(value), Place::Ram(at)) => cartridge.set_ram(at, value),
            (Some(_), _) => {}
        }
    }

    /// Loads bytes until all are there or a cycle comes.
    fn load(
        &mut self,
        half: u8,
        from: u32,
        mut done: u16,
        runs: bool,
        end: u64,
        cartridge: &mut Cartridge,
    ) {
        while self.now < end && u32::from(done) < PAGE_BYTES {
            let address = from.wrapping_add(done.into()) & 0xFF_FFFF;
            let word = &mut self.cache[usize::from(half & 1)].words[usize::from(done / 2)];
            let byte = cartridge.read(address);
            let mut bytes = word.to_le_bytes();
            bytes[usize::from(done & 1)] = byte;
            *word = u16::from_le_bytes(bytes);
            self.now += timing::cartridge(self.ports.load_wait(address));
            done += 1;
        }
        self.work = Work::Load { half, from, done, runs };
        if self.now < end {
            self.cache[usize::from(half & 1)].from = Some(from);
            if runs {
                self.work = Work::Run;
            } else {
                self.stop();
            }
        }
    }

    /// Copies bytes until all were copied or a cycle comes.
    ///
    /// The two sides cannot be the same memory, the ROM cannot be written, and both need something
    /// at their address. If not, the chip is stuck (ikari_01, "DMA").
    fn dma(
        &mut self,
        mut from: u32,
        mut to: u32,
        mut left: u16,
        end: u64,
        cartridge: &mut Cartridge,
    ) {
        while self.now < end && left > 0 {
            match (Place::of(from), Place::of(to)) {
                (Place::Rom(at), Place::Chip(to)) => self.ram[to] = cartridge.rom(at),
                (Place::Ram(at), Place::Chip(to)) => self.ram[to] = cartridge.ram(at),
                (Place::Chip(at), Place::Ram(to)) => cartridge.set_ram(to, self.ram[at]),
                (Place::Rom(at), Place::Ram(to)) => cartridge.set_ram(to, cartridge.rom(at)),
                _ => {
                    self.work = Work::Stuck;
                    return;
                }
            }
            self.now += timing::dma(self.ports.waitstates(from), self.ports.waitstates(to));
            from = from.wrapping_add(1) & 0xFF_FFFF;
            to = to.wrapping_add(1) & 0xFF_FFFF;
            left -= 1;
        }
        self.work = Work::Dma { from, to, left };
        if self.now < end {
            self.stop();
        }
    }

    /// Ends the work, with an interrupt if $7F51 allows one.
    pub(crate) fn stop(&mut self) {
        self.work = Work::Idle;
        if !self.ports.irq_off() {
            self.irq_line = true;
            self.irq_waits = true;
        }
    }

    /// Begins work at a cycle or when what is still being done ends.
    pub(crate) fn begin(&mut self, cycle: u64, work: Work) {
        self.now = self.now.max(cycle);
        self.work = work;
        self.wait_for_bus();
    }

    /// Loading and DMA need the bus, so they come after an access of the program.
    fn wait_for_bus(&mut self) {
        if let (Work::Load { .. } | Work::Dma { .. }, Some(access)) = (self.work, self.access) {
            self.now = self.now.max(access.ready);
        }
    }

    /// Where a page is on the bus. $7F49-$7F4B has the address of page 0 (fullsnes, "Start Address").
    pub(crate) fn page_address(&self, page: u16) -> u32 {
        (self.ports.base() + u32::from(page & PAGE) * PAGE_BYTES) & 0xFF_FFFF
    }

    pub(crate) fn load_work(&mut self, half: u8, from: u32, runs: bool) -> Work {
        self.cache[usize::from(half & 1)].from = None;
        Work::Load { half, from, done: 0, runs }
    }

    /// Goes on in a page, in the half that has it, with one half looked at first. If none has it,
    /// loads it into a half that is not locked, with another choice of the first. If both are
    /// locked, there is no work (ikari_01, "$7f4c").
    fn find(&mut self, page: u16, look: u8, fill: u8) -> Option<Work> {
        let from = self.page_address(page);
        let has = |half: &u8| self.cache[usize::from(*half)].from == Some(from);
        if let Some(half) = [look, look ^ 1].into_iter().find(has) {
            (self.cpu.page, self.cpu.half) = (page, half);
            return Some(Work::Run);
        }
        let half = [fill, fill ^ 1].into_iter().find(|&half| !self.ports.locked(half))?;
        (self.cpu.page, self.cpu.half) = (page, half);
        Some(self.load_work(half, from, true))
    }

    /// A far jump, call or return: the program stays in its half if that has the page. If not, the
    /// other half comes first.
    pub(crate) fn enter(&mut self, page: u16) {
        let half = self.cpu.half & 1;
        match self.find(page, half, half ^ 1) {
            Some(work) => {
                self.work = work;
                self.wait_for_bus();
            }
            None => self.stop(),
        }
    }

    /// Starts the program at $7F4D-$7F4F.
    pub(crate) fn start(&mut self, cycle: u64) {
        let (page, ip) = self.ports.start();
        self.cpu.ip = ip;
        match self.find(page, 0, 0) {
            Some(work) => self.begin(cycle, work),
            None => self.stop(),
        }
    }

    /// The program ran past the last instruction of a page (ikari_01, "CPU misc."). IP is where it
    /// goes on in the next one.
    pub(crate) fn end_of_page(&mut self) {
        if self.cpu.half & 1 == 1 {
            return self.stop();
        }
        let from = self.page_address(self.cpu.p);
        if self.cache[1].from != Some(from) {
            if self.ports.locked(1) {
                return self.stop();
            }
            self.work = self.load_work(1, from, true);
            self.wait_for_bus();
        }
        (self.cpu.page, self.cpu.half) = (self.cpu.p, 1);
    }

    /// Suspends the chip from a cycle on.
    pub(crate) fn suspend(&mut self, cycle: u64, until: u64) {
        let since = self.suspension.map_or(cycle, |suspension| suspension.since);
        self.suspension = Some(Suspension { since, until });
    }

    /// Goes on at a cycle. All that was under way is later by as long as the chip was suspended.
    pub(crate) fn resume(&mut self, cycle: u64) {
        let Some(suspension) = self.suspension.take() else { return };
        let late = cycle.saturating_sub(suspension.since);
        self.now = self.now.saturating_add(late);
        if let Some(access) = &mut self.access {
            access.ready = access.ready.saturating_add(late);
        }
    }

    /// Whether the chip has the cartridge, so that the main processor cannot use it.
    pub(crate) fn has_cartridge(&self) -> bool {
        self.access.is_some()
            || matches!(self.work, Work::Load { .. } | Work::Dma { .. } | Work::Stuck)
    }

    /// Whether the program runs, or waits for a page.
    pub(crate) fn runs(&self) -> bool {
        matches!(self.work, Work::Run | Work::Load { runs: true, .. })
    }

    /// Whether the program or a DMA uses the data RAM.
    pub(crate) fn uses_ram(&self) -> bool {
        let chip = |address| matches!(Place::of(address), Place::Chip(_));
        match self.work {
            Work::Dma { from, to, .. } => chip(from) || chip(to),
            _ => self.runs(),
        }
    }

    /// A time that is not later than when the interrupt line next becomes active by itself: the first
    /// time for which [`Cx4::run_to`] could do that. It is `None` if it cannot, and if the line
    /// is already active.
    ///
    /// While the program runs, its next instruction could end it. That is much too early, and only
    /// matters while interrupts are on. For a load, and for a DMA with the chip's RAM, it is the
    /// end if both kinds of waitstates are the same and are not changed, and earlier if they
    /// differ. Where one is changed, it has to be asked again.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        if self.irq_line || self.ports.irq_off() {
            return None;
        }
        // Each byte of a load or a DMA is on the cartridge's bus at least once.
        let byte = timing::cartridge(self.ports.rom_wait().min(self.ports.ram_wait()));
        let left = match self.work {
            Work::Idle | Work::Stuck => return None,
            Work::Run => 0,
            Work::Load { done, .. } => u64::from(PAGE_BYTES).saturating_sub(done.into()) * byte,
            Work::Dma { left, .. } => u64::from(left) * byte,
        };
        let late = match self.suspension {
            Some(Suspension { until: u64::MAX, .. }) => return None,
            Some(Suspension { since, until }) => until - since,
            None => 0,
        };
        Some(self.rate.after(self.now.saturating_add(left).saturating_add(late)))
    }
}

const _: () = assert!(RAM_SIZE == 0xC00, "`Place::Chip` is below it");
