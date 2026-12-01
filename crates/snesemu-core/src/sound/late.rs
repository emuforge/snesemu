//! The S-DSP behind the sound processor.
//!
//! The chip does one step in each cycle, before the processor's access in the same cycle. Here it does
//! them later, many at once, which takes much less time ([`Dsp::run`]). **It catches up before
//! something could tell:**
//!
//! - a read of a register that it changes by itself, and a write to one that could do anything,
//! - a change of memory that it could use, and any use of memory that its echo could write,
//! - the end of a frame, a reset and a savestate.
//!
//! Which memory that is, the chip says itself for some time ahead ([`Dsp::access`]). **It can be too much,
//! and never too little.** It is found again when that time is over, and after a change of what it
//! depends on. Until then, everything counts as used.

use snes_dsp::{Access, Dsp, EchoBytes, Pages, STEPS};

use super::{Rest, SAMPLES};

/// How many samples it looks ahead.
const AHEAD: u32 = 32;

/// How far the S-DSP is behind, and which memory it could use. This is found ahead, so it is not in a state.
#[derive(Clone, Debug)]
pub(super) struct Late {
    /// How many steps it did since the console was turned on.
    steps: u64,
    /// The first cycle for which the pages are not known.
    until: u64,
    /// The pages that the chip could use. Nearly all uses of memory only look at these.
    used: Pages,
    /// All that is known.
    access: Access,
}

/// When nothing is known.
const ALL: Access =
    Access { reads: Pages::ALL, writes: Pages::ALL, voices: Pages::ALL, echo: EchoBytes::NONE };

impl Late {
    /// It is not behind, and nothing is known.
    pub(super) const fn at(now: u64) -> Self {
        Self { steps: now, until: 0, used: Pages::ALL, access: ALL }
    }

    /// Whether it is not behind.
    pub(super) const fn is_at(&self, now: u64) -> bool {
        self.steps == now
    }

    /// The first cycle for which the pages are not known.
    pub(super) const fn until(&self) -> u64 {
        self.until
    }

    /// After a change that the pages could depend on.
    pub(super) const fn forget(&mut self) {
        (self.until, self.used, self.access) = (0, Pages::ALL, ALL);
    }

    /// Whether the echo could write to this address's page.
    #[inline(always)]
    pub(super) const fn is_written(&self, address: u16) -> bool {
        self.access.writes.contains(address)
    }

    /// Whether the chip could read or write this address's page.
    #[inline(always)]
    pub(super) const fn is_used(&self, address: u16) -> bool {
        self.used.contains(address)
    }
}

impl Rest {
    /// The S-DSP does its steps up to a cycle, without that one's.
    pub(super) fn catch_up_to(&mut self, cycle: u64) {
        let Self { late, dsp, ram, samples, .. } = self;
        let steps = cycle - late.steps;
        late.steps = cycle;
        // It is far less than a second, as each frame ends with this.
        dsp.run(steps as u32, ram, &mut |left, right| {
            if samples.len() < SAMPLES {
                samples.extend([left, right]);
            }
        });
    }

    /// Nothing is behind any more.
    pub(super) fn finish(&mut self) {
        self.catch_up_to(self.now);
    }

    /// Makes sure that the pages are known for the next cycles, which are only a few.
    #[inline(always)]
    pub(super) fn look_ahead(&mut self, cycles: u64) {
        if self.now + cycles > self.late.until {
            self.find_pages();
        }
    }

    /// It only catches up to the start of a sample, as whole samples are faster. What is left until now is in
    /// the time for which the pages were known, so nothing has changed what it will do there.
    #[cold]
    #[inline(never)]
    fn find_pages(&mut self) {
        let behind = self.now - self.late.steps;
        let begun = (u64::from(self.dsp.next_step()) + behind) % u64::from(STEPS);
        if begun < behind {
            self.catch_up_to(self.now - begun);
        }
        let access = Dsp::access(&self.dsp, &self.ram, AHEAD);
        let used = |at: usize| access.reads.0[at] | access.writes.0[at];
        self.late.until = self.late.steps + u64::from(AHEAD * u32::from(STEPS));
        self.late.used = Pages([used(0), used(1), used(2), used(3)]);
        self.late.access = access;
    }

    /// Before memory is read on a page that the echo could write.
    #[cold]
    #[inline(never)]
    pub(super) fn before_read(&mut self, address: u16) {
        if self.late.until == 0 || self.late.access.changes(address) {
            self.catch_up_to(self.now + 1);
            // The echo can change it at any time, so this is no wait.
            self.changed = true;
        }
    }

    /// Before memory is written on a page that the chip could use.
    #[cold]
    #[inline(never)]
    pub(super) fn before_write(&mut self, address: u16, value: u8) {
        let unknown = self.late.until == 0;
        let access = self.late.access;
        if unknown || access.changes(address) {
            self.catch_up_to(self.now + 1);
            self.changed = true;
        }
        // Where the chip only reads, the same value again cannot be seen.
        if self.ram[usize::from(address)] != value && (unknown || access.uses(address)) {
            self.catch_up_to(self.now + 1);
            if access.voices.contains(address) {
                self.late.forget();
            }
        }
    }
}
