//! Looking ahead, so that a running GSU can be left alone for longer.

use crate::Gsu;
use crate::memory::{Log, Memory};

/// How many bytes of the RAM can be put back.
const ROOM: usize = 1024;
/// The most bytes that one instruction writes: 8 planes.
const MOST: usize = 8;
/// How many instructions it can look ahead while it keeps SFR for each.
const STEPS: usize = 1024;
/// It keeps SFR until it has looked ahead this often without a read of it. **A guess:** other values were
/// not timed.
const WATCHED: u8 = 2;
/// It does not look less far than this, in clocks. **A guess:** other values were not timed.
const SHORTEST: u64 = 64;

/// Runs a [`Gsu`] before its time comes, and takes it back when somebody looks.
///
/// Any instruction of the GSU can be followed by STOP, so [`Gsu::next_event`] is only a few
/// clocks ahead. But while it runs, the main processor can only change it with SFR and SCMR. So
/// it can run ahead, and if nothing happens until then, that was its normal work. If something
/// does, [`Ahead::settle`] puts back the GSU and the RAM, and runs them to the exact time.
///
/// **Programs that wait for the GSU read SFR's low byte again and again.** After the first of these reads,
/// it is kept for each instruction, so [`Ahead::status`] has it for any time, and undoes nothing. In a
/// game that hardly reads it, keeping it took 8% of all time, so it is only kept while it is read.
///
/// **It looks as far ahead as it has been since it was last disturbed,** and not at all below 64
/// clocks. So what is undone is never much more than what was needed.
///
/// # How it is used
///
/// - [`Ahead::look`] instead of [`Gsu::next_event`].
/// - **[`Ahead::settle`] before anything else uses the GSU or the RAM:** [`Gsu::read`],
///   [`Gsu::write`], [`Gsu::run_to`], a saved state or a hash. [`Gsu::running`], [`Gsu::has_rom`],
///   [`Gsu::has_ram`] and [`Gsu::irq`] need nothing: they stay right until the time that `look` gave.
/// - **[`Ahead::reach`] is enough before the main processor's access to ROM or RAM that the GSU has,**
///   as it only depends on these. Memory that the GSU does not have needs nothing.
/// - **[`Ahead::status`] first when the main processor reads a register.** It needs `settle` only if this
///   gives nothing.
/// - **[`Ahead::forget`] when the GSU or the RAM was replaced,** as by a reset or a loaded state.
///
/// After [`Ahead::settle`], the GSU and the RAM are the same as without it. So it
/// is no part of a saved state.
#[derive(Clone, Debug)]
pub struct Ahead {
    /// The GSU before it ran ahead.
    start: Gsu,
    /// It has run to this time. 0 is that it did not run ahead.
    until: u64,
    /// When it was last disturbed.
    disturbed: u64,
    undo: Undo,
    /// How many of its steps [`Ahead::status`] knows to be over.
    over: usize,
    /// How often it still keeps SFR.
    watched: u8,
    /// Whether the current `undo.steps` also tracked prefix changes for SFR high byte (`$3031`).
    has_high: bool,
}

/// What it has is no part of the GSU's state.
impl PartialEq for Ahead {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Ahead {}

/// What the RAM and SFR had before, with the oldest first.
#[derive(Clone, Debug)]
struct Undo {
    /// An index in the RAM, and the byte that was there in the lowest 8 bits.
    bytes: [u32; ROOM],
    used: usize,
    /// When it ran ahead.
    start: u64,
    /// SFR after each instruction, as [`Undo::add`] packs it.
    steps: [u64; STEPS],
    done: usize,
}

/// What [`Ahead::status`] needs to know after an instruction.
struct Step {
    /// Until when the ROM buffer reads, or that it waits for the ROM.
    ready: u64,
    waits: bool,
    flags: u8,
    /// SFR high byte without bit 7 (IRQ): `alt | (with << 4)`.
    high: u8,
}

impl Undo {
    /// Where the parts are: the flags are at the bottom, where SFR has them.
    const WAITS: u64 = 1;
    const READY: u32 = 8;
    const PREFIX: u32 = 19;
    const BEGAN: u32 = 24;
    /// No read of the ROM buffer ends later than this after its instruction began.
    const LATEST: u64 = (1 << (Self::PREFIX - Self::READY)) - 1;

    #[inline]
    fn add(&mut self, began: u64, gsu: &Gsu) {
        let ready = gsu.rom_ready.saturating_sub(began);
        debug_assert!(ready <= Self::LATEST);
        let prefix = u64::from(gsu.prefix.alt & 3) | u64::from(gsu.prefix.with) << 2;
        self.steps[self.done & (STEPS - 1)] = (began - self.start) << Self::BEGAN
            | prefix << Self::PREFIX
            | ready << Self::READY
            | u64::from(gsu.flags())
            | u64::from(gsu.rom_waiting);
        self.done += 1;
    }

    fn step(&self, index: usize) -> Step {
        let step = self.steps[index];
        let began = self.start + (step >> Self::BEGAN);
        let prefix = (step >> Self::PREFIX) as u8;
        Step {
            ready: began + (step >> Self::READY & Self::LATEST),
            waits: step & Self::WAITS != 0,
            flags: step as u8 & !(Self::WAITS as u8),
            high: (prefix & 3) | ((prefix & 4) << 2),
        }
    }
}

/// Keeps what is needed to undo a run, and SFR if `STATUS` says so (plus prefix changes if `HIGH`).
struct Keeps<'a, const STATUS: bool, const HIGH: bool>(&'a mut Undo);

impl<const STATUS: bool, const HIGH: bool> Log for Keeps<'_, STATUS, HIGH> {
    const TRACK_PREFIX: bool = HIGH;

    #[inline]
    fn note(&mut self, index: usize, old: u8) {
        self.0.bytes[self.0.used] = (index as u32) << 8 | u32::from(old);
        self.0.used += 1;
    }

    #[inline]
    fn did(&mut self, began: u64, gsu: &Gsu) {
        if STATUS {
            self.0.add(began, gsu);
        }
    }

    #[inline]
    fn has_room(&self) -> bool {
        self.0.used <= ROOM - MOST && (!STATUS || self.0.done < STEPS)
    }
}

impl Default for Ahead {
    fn default() -> Self {
        Self::new()
    }
}

impl Ahead {
    /// One that has not looked ahead yet. It has about 13 KB, and never needs more.
    pub const fn new() -> Self {
        Self {
            start: Gsu::new(crate::Model::Gsu2),
            until: 0,
            disturbed: 0,
            undo: Undo { bytes: [0; ROOM], used: 0, start: 0, steps: [0; STEPS], done: 0 },
            over: 0,
            watched: 0,
            has_high: false,
        }
    }

    /// The same as [`Gsu::next_event`] after a [`Gsu::run_to`] to `clock`, but usually much
    /// later. It is exact when the GSU stops before that. It looks no further than `limit`,
    /// such as the end of a frame.
    ///
    /// Times must not go back from one call to the next, and neither may those for
    /// [`Ahead::settle`].
    pub fn look(
        &mut self,
        gsu: &mut Gsu,
        clock: u64,
        limit: u64,
        rom: &[u8],
        ram: &mut [u8],
    ) -> Option<u64> {
        if clock < self.until {
            return gsu.next_event();
        }
        self.keep();
        gsu.run_to(clock, rom, ram);
        let soon = gsu.next_event()?;
        let end = limit.min(clock + clock.saturating_sub(self.disturbed));
        if gsu.stopping || end < clock + SHORTEST {
            return Some(soon);
        }

        self.start.clone_from(gsu);
        let pace = gsu.pace();
        // STOP is not ended here. So nothing that the main processor can see without
        // `settle` changes.
        if self.watched == 0 {
            gsu.run(end, &mut Memory::new(rom, ram, pace, Keeps::<false, false>(&mut self.undo)));
        } else {
            self.watched -= 1;
            // What SFR has before the first instruction. It counts as one that is over.
            self.undo.start = clock.min(gsu.clock);
            self.undo.add(self.undo.start, gsu);
            gsu.run(end, &mut Memory::new(rom, ram, pace, Keeps::<true, false>(&mut self.undo)));
        }
        // This is where `run` ended. It ends early for STOP and when the log is full.
        // Until STOP ends, or the next instruction starts, nothing is done.
        self.until = gsu.clock.min(end);
        gsu.next_event()
    }

    /// The time up to which the GSU has already run ahead and stays running (`GO` set).
    /// `0` if it is not ahead.
    #[inline]
    #[must_use]
    pub fn until(&self) -> u64 {
        self.until
    }

    /// Runs the GSU ahead while it is running (even if its interrupt is masked in CFGR), up to
    /// `limit`, and returns the time up to which `GO` is guaranteed to remain set (`0` if not ahead).
    /// When `need_high` is true, prefix changes are also logged so SFR high byte (`$3031`) can be
    /// served without undoing.
    pub fn look_running(
        &mut self,
        gsu: &mut Gsu,
        clock: u64,
        limit: u64,
        need_high: bool,
        rom: &[u8],
        ram: &mut [u8],
    ) -> u64 {
        if clock < self.until && (!need_high || self.has_high) {
            return self.until;
        }
        if clock < self.until {
            // Already ahead without high-byte tracking; settle once to switch to high-byte tracking.
            self.settle(gsu, clock, rom, ram);
        } else {
            self.keep();
            gsu.run_to(clock, rom, ram);
        }
        if !gsu.running || gsu.stopping || limit <= clock {
            return 0;
        }
        let end = limit;
        self.start.clone_from(gsu);
        let pace = gsu.pace();
        // Keep SFR steps so boundary `$3030`/`$3031` reads before `self.until` never trigger an undo.
        self.watched = WATCHED;
        self.has_high = need_high;
        self.undo.start = clock.min(gsu.clock);
        self.undo.add(self.undo.start, gsu);
        if need_high {
            gsu.run(end, &mut Memory::new(rom, ram, pace, Keeps::<true, true>(&mut self.undo)));
        } else {
            gsu.run(end, &mut Memory::new(rom, ram, pace, Keeps::<true, false>(&mut self.undo)));
        }
        self.until = gsu.clock.min(end);
        self.until
    }

    /// Runs the GSU exactly to `clock`, as [`Gsu::run_to`] does. If it ran further, that is
    /// undone first. It counts as disturbed.
    pub fn settle(&mut self, gsu: &mut Gsu, clock: u64, rom: &[u8], ram: &mut [u8]) {
        if clock < self.until {
            gsu.clone_from(&self.start);
            for byte in self.undo.bytes[..self.undo.used].iter().rev() {
                ram[(byte >> 8) as usize] = *byte as u8;
            }
        }
        self.forget(clock);
        gsu.run_to(clock, rom, ram);
    }

    /// Runs the GSU to `clock` if it has not got there yet. After this, [`Gsu::running`],
    /// [`Gsu::has_rom`], [`Gsu::has_ram`] and [`Gsu::irq`] are as they are at that time. Nothing is undone, and
    /// it does not count as disturbed.
    pub fn reach(&mut self, gsu: &mut Gsu, clock: u64, rom: &[u8], ram: &mut [u8]) {
        if clock >= self.until {
            self.keep();
            gsu.run_to(clock, rom, ram);
        }
    }

    /// What [`Gsu::read`] gives at `clock`, after [`Ahead::settle`] to that time. But this undoes nothing,
    /// and does not count as disturbed. It only has SFR's low byte, while it is ahead and has kept
    /// it. `None` is that it does not have it. This also tells it what the main processor reads.
    pub fn status(&mut self, gsu: &Gsu, address: u32, clock: u64) -> Option<u8> {
        if gsu.status_byte(address) != Some(0) {
            return None;
        }
        self.status_byte(gsu, address, clock)
    }

    /// Like [`Ahead::status`], and also gives SFR's high byte (`$3031`) while the raw IRQ flag is
    /// clear (so reading it has no side effect).
    pub fn status_byte(&mut self, gsu: &Gsu, address: u32, clock: u64) -> Option<u8> {
        let byte = gsu.status_byte(address)?;
        if byte == 1 && (gsu.irq_flag() || !self.has_high) {
            return None;
        }
        self.watched = WATCHED;
        if clock >= self.until || self.undo.done == 0 {
            return None;
        }
        // An instruction is done when it starts, if that is before this time.
        if self.over + 1 < self.undo.done && clock > self.undo.start {
            let delta = clock - self.undo.start;
            if delta >= (1 << (64 - Undo::BEGAN)) {
                self.over = self.undo.done - 1;
            } else {
                let limit = delta << Undo::BEGAN;
                let rest = &self.undo.steps[self.over + 1..self.undo.done];
                self.over += rest.partition_point(|&step| step < limit);
            }
        }
        let Step { ready, waits, flags, high } = self.undo.step(self.over);
        if byte == 0 {
            // It runs, as it cannot stop before `until`.
            Some(flags | 0x20 | u8::from(waits || ready > clock) << 6)
        } else {
            Some(high)
        }
    }

    /// Forgets what it did, without undoing it: the GSU or the RAM was replaced at this time.
    pub fn forget(&mut self, clock: u64) {
        self.keep();
        self.disturbed = clock;
    }

    /// What it ran ahead is not ahead any more.
    fn keep(&mut self) {
        self.until = 0;
        self.has_high = false;
        (self.undo.used, self.undo.done, self.over) = (0, 0, 0);
    }
}
