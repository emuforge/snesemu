//! Loops of the SA-1's program that only wait.
//!
//! A step that goes back can end one round of a loop. **When the processor is then exactly as after the last
//! step that went back, and nothing was different in between, the next round is the same, and so are
//! all after it.** They are until something from outside changes:
//!
//! - **The main processor** writes something. Until then, the chip runs up to that time, and everything
//!   here is forgotten.
//! - **The timer** sets its flag, which could also be an interrupt. No round counts that could get there.
//! - **DMA and character conversion** write by themselves. While there are any, no loop is found. Only a write
//!   starts one.
//!
//! "Nothing was different" means that nothing was written, and that the program read only memory, CFR, and
//! registers that are always 0. The results of the arithmetic depend on the time, and so do the
//! timer's counters. Reading variable-length data can change it. An NMI that was entered, and a flag of
//! the timer that was set, count as a difference too.
//!
//! What is here follows from how the chip ran. It is no part of a state, or of a comparison.

use snes_65816::Cpu;

use crate::chip::{Chip, Side};
use crate::timing::LONGEST;

/// What was found.
#[derive(Clone, Debug)]
pub(crate) struct Waiting {
    /// The processor after the last step that went back, and its time.
    cpu: Cpu,
    clock: u64,
    /// Whether something was different since then.
    pub changed: bool,
    /// How long a round takes, if it waits.
    round: u64,
    /// All steps that begin before this time are in rounds that are the same. 0 is that it does not
    /// wait.
    until: u64,
}

/// Two chips that are the same do the same, whatever was found.
impl PartialEq for Waiting {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Waiting {}

impl Waiting {
    pub(crate) fn new() -> Self {
        Self { cpu: Cpu::new(), clock: 0, changed: true, round: 1, until: 0 }
    }

    /// Something from outside is different now.
    pub(crate) fn forget(&mut self) {
        (self.changed, self.until) = (true, 0);
    }

    /// The time before which the program changes nothing. 0 is that this is not known.
    #[inline(always)]
    pub(crate) fn until(&self) -> u64 {
        self.until
    }

    /// Passes all whole rounds up to a time. After it, the loop may end.
    #[inline]
    pub(crate) fn pass(&mut self, chip: &mut Chip, clock: u64) {
        if self.until != 0 {
            let end = clock.min(self.until);
            chip.clock += end.saturating_sub(chip.clock) / self.round * self.round;
            if clock > self.until {
                self.forget();
            }
        }
    }

    /// A step went back, or stayed where it is. Finds out if it waits, and passes all rounds up to a time.
    #[inline]
    pub(crate) fn went_back(&mut self, cpu: &Cpu, side: &mut Side, clock: u64) {
        // In a loop that waits, all that is here stays right.
        if self.until != 0 {
            return;
        }
        let now = side.chip.clock;
        if !self.changed && self.cpu == *cpu && now > self.clock && !side.chip.is_unsettled() {
            // It can be much too early, when the timer's flag does not matter.
            let until = side.chip.timer.at.saturating_sub(LONGEST);
            if until > now && side.chip.dma.conversion.is_none() {
                (self.round, self.until) = (now - self.clock, until);
                return self.pass(side.chip, clock);
            }
        }
        (self.cpu, self.clock, self.changed) = (*cpu, now, false);
    }
}
