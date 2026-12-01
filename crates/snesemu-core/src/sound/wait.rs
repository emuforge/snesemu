//! Passing the sound processor's waits.
//!
//! Music programs wait for a timer or for the main processor. **When the sound processor goes back, all of
//! it is as it was at an earlier time, and nothing has changed since, it does the same again.**
//! So whole rounds are passed, up to the first that could be different. The rest is run. Nothing has
//! changed when:
//!
//! - no write changed memory, a port, the S-DSP's address or one of its registers, and there was none to
//!   another register,
//! - nothing was read that the S-DSP changes: some of its registers, and memory that its echo could write,
//! - the timers that were read had nothing. Each says when it next has something ([`Timer::next_output`]).
//!
//! The ports only change between two calls of [`Sound::run`](super::Sound), and a [`Wait`] is for one call.
//! The S-DSP falls behind meanwhile. A round can only be as long as what the copies find.

use snes_spc700::Spc700;

use super::Rest;
#[cfg(doc)]
use super::timer::Timer;

/// The most steps back before a new copy is made.
const MOST: u32 = 64;

/// Finds waits. A round can go back several times, so a copy is kept for 1, 2, 4 and more of these steps.
pub(super) struct Wait {
    copy: Option<Spc700>,
    /// The cycle of the copy.
    at: u64,
    /// How many steps back are left for this copy, and how many it had.
    left: u32,
    steps: u32,
}

impl Wait {
    pub(super) const fn new() -> Self {
        Self { copy: None, at: 0, left: 0, steps: 0 }
    }

    /// The processor went back. If that is a wait, passes rounds that end at `end` or before.
    #[inline]
    pub(super) fn look(&mut self, cpu: &Spc700, rest: &mut Rest, end: u64) {
        if rest.changed || self.copy.is_none() {
            self.steps = 1;
        } else if self.copy.as_ref() == Some(cpu) {
            let round = rest.now - self.at;
            let until = rest.same_until().min(end);
            let rounds = until.saturating_sub(rest.now) / round;
            rest.now += rounds * round;
            rest.passed += rounds * round;
            self.steps = 1;
        } else if self.left > 1 {
            self.left -= 1;
            return;
        } else {
            self.steps = (self.steps * 2).min(MOST);
        }
        self.left = self.steps;
        self.copy = Some(cpu.clone());
        self.at = rest.now;
        (rest.changed, rest.timers_read) = (false, 0);
    }
}

impl Rest {
    /// The first cycle in which a wait could get another value.
    fn same_until(&self) -> u64 {
        let read = |&(timer, _): &(usize, _)| self.timers_read >> timer & 1 != 0;
        let timers = self.timers.iter().enumerate().filter(read);
        timers.filter_map(|(_, timer)| timer.next_output()).fold(self.late.until(), u64::min)
    }
}
