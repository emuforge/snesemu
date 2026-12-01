//! Looking ahead, so that a running GSU can be left alone for longer.

use crate::Gsu;
use crate::memory::{Log, Memory};

/// How many bytes of the RAM can be put back.
const ROOM: usize = 1024;
/// The most bytes that one instruction writes: 8 planes.
const MOST: usize = 8;
/// It does not look less far than this, in clocks. **A guess:** other values were not timed.
const SHORTEST: u64 = 64;

/// Runs a [`Gsu`] before its time comes, and takes it back when somebody looks.
///
/// Any instruction of the GSU can be followed by STOP, so [`Gsu::next_event`] is only a few
/// clocks ahead. But while it runs, the main processor can only change it with SFR and SCMR. So
/// it can run ahead, and if nothing happens until then, that was its normal work. If something
/// does, [`Ahead::settle`] puts back the GSU and the RAM, and runs them to the exact time.
///
/// **It looks as far ahead as it has been since it was last disturbed,** and not at all below 64
/// clocks. So what is undone is never much more than what was needed.
///
/// **`examples/speed.rs` was run twice, with one program of arithmetic.** For a GSU that is not
/// disturbed, this took 0% and 5% more time than one call for everything, and
/// [`Gsu::next_event`] alone took 35% and 33% more. **With SFR read every 30 clocks, this was
/// 24% and 40% slower than [`Gsu::next_event`] alone.** Games were not measured, so count how
/// often they read SFR before using this.
///
/// # How it is used
///
/// - [`Ahead::look`] instead of [`Gsu::next_event`].
/// - **[`Ahead::settle`] before anything else uses the GSU or the RAM:** [`Gsu::read`],
///   [`Gsu::write`], [`Gsu::run_to`], a saved state, a hash, or the main processor's access to
///   ROM or RAM that the GSU has. [`Gsu::running`], [`Gsu::has_rom`], [`Gsu::has_ram`] and
///   [`Gsu::irq`] need nothing: they stay right until the time that `look` gave.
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
}

/// What the RAM had before, with the oldest first.
#[derive(Clone, Debug)]
struct Undo {
    /// An index in the RAM, and the byte that was there in the lowest 8 bits.
    bytes: [u32; ROOM],
    used: usize,
}

impl Log for &mut Undo {
    #[inline]
    fn note(&mut self, index: usize, old: u8) {
        self.bytes[self.used] = (index as u32) << 8 | u32::from(old);
        self.used += 1;
    }

    #[inline]
    fn has_room(&self) -> bool {
        self.used <= ROOM - MOST
    }
}

impl Default for Ahead {
    fn default() -> Self {
        Self::new()
    }
}

impl Ahead {
    /// One that has not looked ahead yet. It has about 5 KB, and never needs more.
    pub const fn new() -> Self {
        Self {
            start: Gsu::new(crate::Model::Gsu2),
            until: 0,
            disturbed: 0,
            undo: Undo { bytes: [0; ROOM], used: 0 },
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
        // STOP is not ended here. So nothing that the main processor can see without
        // `settle` changes.
        gsu.run(end, &mut Memory { rom, ram, pace: gsu.pace(), log: &mut self.undo });
        // This is where `run` ended. It ends early for STOP and when the log is full.
        // Until STOP ends, or the next instruction starts, nothing is done.
        self.until = gsu.clock.min(end);
        gsu.next_event()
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

    /// Forgets what it did, without undoing it: the GSU or the RAM was replaced at this time.
    pub fn forget(&mut self, clock: u64) {
        self.keep();
        self.disturbed = clock;
    }

    /// What it ran ahead is not ahead any more.
    fn keep(&mut self) {
        self.until = 0;
        self.undo.used = 0;
    }
}
