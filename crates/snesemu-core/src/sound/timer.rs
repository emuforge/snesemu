//! One of the sound processor's timers. **Nothing counts in each cycle:** what happened is worked out
//! when a timer is looked at or changed.
//!
//! A timer has three stages (SNESdev Wiki, "S-SMP", and anomie's timing document at
//! <https://wiki.superfamicom.org/timing>): a divider, which always runs, a count up to the target, and
//! an output of four bits. These are guesses, as the documents do not say or differ:
//!
//! - The dividers start at 0 when the console is turned on.
//! - The count is compared for being equal to the target. So with a target that is set at or
//!   below the count, it first goes on through 255.
//! - The count and the output are cleared when a timer is turned on ("S-SMP"), and not while it is
//!   off (fullsnes).

use forge_state::state_struct;

/// A timer. Times are in the sound processor's cycles since the console was turned on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    /// How many cycles the divider has, as a power of two.
    divider: u32,
    /// When it was last brought up to date.
    time: u64,
    /// Whether it is on, by CONTROL and by TEST.
    on: bool,
    running: bool,
    target: u8,
    count: u8,
    output: u8,
}
// The divider is how the timer was made.
state_struct!(Timer { time, on, running, target, count, output } skip { divider });

impl Timer {
    /// Whether it can be like this: it was loaded. It was saved after it was brought up to `now`.
    #[must_use]
    pub const fn is_sane(&self, now: u64) -> bool {
        self.time == now && self.output < 16
    }

    /// A timer whose divider has `1 << divider` cycles.
    #[must_use]
    pub const fn new(divider: u32) -> Self {
        Self { divider, time: 0, on: false, running: true, target: 0, count: 0, output: 0 }
    }

    /// How many counts there are until the output next changes: 1 to 256.
    fn left(&self) -> u64 {
        u64::from(self.target.wrapping_sub(self.count).wrapping_sub(1)) + 1
    }

    /// Brings it up to a time, which is not before the last one.
    #[inline]
    pub fn catch_up(&mut self, now: u64) {
        let ticks = (now >> self.divider) - (self.time >> self.divider);
        self.time = now;
        if !(self.on && self.running) || ticks == 0 {
            return;
        }
        let left = self.left();
        if ticks < left {
            self.count = self.count.wrapping_add(ticks as u8);
            return;
        }
        // From here on, it counts from 0 to the target each time.
        let each = u64::from(self.target.wrapping_sub(1)) + 1;
        let rest = ticks - left;
        self.output = (u64::from(self.output) + 1 + rest / each) as u8 & 0x0F;
        self.count = (rest % each) as u8;
    }

    /// Reads the output, which clears it.
    pub fn read(&mut self, now: u64) -> u8 {
        self.catch_up(now);
        std::mem::take(&mut self.output)
    }

    /// Sets the target. 0 is 256.
    pub fn set_target(&mut self, target: u8, now: u64) {
        self.catch_up(now);
        self.target = target;
    }

    /// Turns it on or off, by CONTROL.
    pub fn set_on(&mut self, on: bool, now: u64) {
        self.catch_up(now);
        if on && !self.on {
            (self.count, self.output) = (0, 0);
        }
        self.on = on;
    }

    /// Lets all timers run or stops them, by TEST.
    pub fn set_running(&mut self, running: bool, now: u64) {
        self.catch_up(now);
        self.running = running;
    }

    /// The first time at which the output is another one, if nothing changes before then. It is
    /// for passing waits, which is not built yet. Its test keeps it right until then.
    #[cfg(test)]
    pub fn next_output(&self) -> Option<u64> {
        let ticks = (self.time >> self.divider) + self.left();
        (self.on && self.running).then_some(ticks << self.divider)
    }
}

#[cfg(test)]
mod tests {
    use super::Timer;

    /// The same, tick by tick.
    struct Exact {
        timer: Timer,
        now: u64,
    }

    impl Exact {
        fn cycle(&mut self) {
            self.now += 1;
            let timer = &mut self.timer;
            timer.time = self.now;
            if self.now.is_multiple_of(1 << timer.divider) && timer.on && timer.running {
                timer.count = timer.count.wrapping_add(1);
                if timer.count == timer.target {
                    timer.count = 0;
                    timer.output = (timer.output + 1) % 16;
                }
            }
        }
    }

    fn random(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    #[test]
    fn catching_up_is_the_same_as_each_cycle_and_the_next_output_is_never_late() {
        for (seed, divider) in (1..=300).flat_map(|seed| [(seed, 4), (seed, 7)]) {
            let mut state = 0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed);
            let mut exact = Exact { timer: Timer::new(divider), now: 0 };
            let mut late = Timer::new(divider);
            for _ in 0..40 {
                let cycles = match random(&mut state) % 3 {
                    0 => random(&mut state) % 4,
                    1 => random(&mut state) % 300,
                    _ => random(&mut state) % 50_000,
                };
                let (output, next) = (exact.timer.output, exact.timer.next_output());
                let mut changed = None;
                for _ in 0..cycles {
                    exact.cycle();
                    if exact.timer.output != output && changed.is_none() {
                        changed = Some(exact.now);
                    }
                }
                if let Some(changed) = changed {
                    assert_eq!(Some(changed), next);
                } else if let Some(next) = next {
                    assert!(next > exact.now);
                }
                let now = exact.now;
                late.catch_up(now);
                assert_eq!(late, exact.timer, "{seed}");
                let value = random(&mut state) as u8;
                for timer in [&mut late, &mut exact.timer] {
                    match value % 6 {
                        0 => timer.set_target(value / 6, now),
                        1 => timer.set_target(0, now),
                        2 | 3 => timer.set_on(value & 64 != 0 || value & 8 != 0, now),
                        4 => timer.set_running(value & 0xC0 != 0, now),
                        _ => {
                            timer.read(now);
                        }
                    }
                }
                assert_eq!(late, exact.timer, "{seed}");
            }
        }
    }

    #[test]
    fn a_target_of_0_is_256_and_reading_clears_the_output() {
        let mut timer = Timer::new(4);
        timer.set_on(true, 0);
        assert_eq!((timer.next_output(), timer.read(255 * 16)), (Some(256 * 16), 0));
        assert_eq!((timer.read(256 * 16), timer.read(256 * 16)), (1, 0));
        // It has only four bits.
        assert_eq!(timer.read(256 * 16 * 18), 1);
    }
}
