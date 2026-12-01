//! The H/V timer: $2210 to $2215, and $2302 to $2305. From fullsnes, "SA-1 Timer", and the
//! Super Famicom Development Wiki's "SA-1 Registers".
//!
//! In HV mode, there is one count for each dot of 4 clocks, with 341 dots in a line, and 262 or 312
//! lines (PAL). In linear mode, it is one counter with 18 bits: H is its lower half and V its upper
//! one. These are guesses, as the documents do not say, or only guess too:
//!
//! - The linear mode also counts once in 4 clocks.
//! - No line is shorter or longer, and the timer is not tied to the picture.
//! - **$2212 to $2215 are what the counters are compared with.** fullsnes says that their meaning
//!   is "totally unknown", and that this is more likely than that they set the counters.
//! - **The interrupt comes when the counters reach them:** with only H enabled, once in each line
//!   (or every 512 counts). With only V, at the start of that line. With both, when both are the
//!   same. This is how the console's own timer works. A value that the counters never have gives
//!   none.
//! - The start at 0 itself is no interrupt, and neither is a register that is changed to
//!   what the counters have. A change of the mode starts them at 0 again.

use forge_state::state_struct;

use crate::{NEVER, Region};

/// The clocks of one count.
const DOT: u64 = 4;
/// The dots of a line, in HV mode.
const DOTS: u64 = 341;
/// The counts of each half, in linear mode.
const HALF: u64 = 512;

/// Bits of TMC.
const BY_H: u8 = 0x01;
const BY_V: u8 = 0x02;
const LINEAR: u8 = 0x80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Timer {
    lines: u64,
    /// TMC, HCNT and VCNT.
    control: u8,
    h: u16,
    v: u16,
    /// When the counters were 0.
    start: u64,
    /// When the next interrupt comes. It is always after the time up to which the chip has run.
    pub at: u64,
    /// What a read of $2302 latched.
    latched: [u16; 2],
}
// `at` follows from the others and the time: `Timer::loaded`.
state_struct!(Timer { control, h, v, start, latched } skip { lines, at });

impl Timer {
    /// Finds what is not in a state, at the time of the state, and says whether the rest can be.
    pub(crate) fn loaded(&mut self, now: u64) -> bool {
        let sane = self.h < 0x200 && self.v < 0x200 && self.start <= now;
        if sane {
            self.find(now);
        }
        sane
    }

    pub(crate) fn new(region: Region) -> Self {
        let lines = match region {
            Region::Ntsc => 262,
            Region::Pal => 312,
        };
        Self { lines, control: 0, h: 0, v: 0, start: 0, at: NEVER, latched: [0; 2] }
    }

    /// The console's reset. HCNT and VCNT have no documented value, and stay. That the counters
    /// start at 0 is a guess.
    pub(crate) fn reset(&mut self, clock: u64) {
        self.control = 0;
        self.restart(clock);
    }

    /// Writes CTR.
    pub(crate) fn restart(&mut self, clock: u64) {
        self.start = clock;
        self.find(clock);
    }

    /// Writes TMC.
    pub(crate) fn write_control(&mut self, value: u8, clock: u64) {
        if (self.control ^ value) & LINEAR != 0 {
            self.start = clock;
        }
        self.control = value;
        self.find(clock);
    }

    /// Writes $2212 to $2215.
    pub(crate) fn write_count(&mut self, register: u16, value: u8, clock: u64) {
        let count = if register < 0x2214 { &mut self.h } else { &mut self.v };
        *count = match register & 1 {
            0 => *count & 0x100 | u16::from(value),
            _ => *count & 0x0FF | u16::from(value & 1) << 8,
        };
        self.find(clock);
    }

    /// Finds the first interrupt after a time.
    pub(crate) fn find(&mut self, after: u64) {
        self.at = NEVER;
        let (line, lines) = match self.control & LINEAR {
            0 => (DOTS, self.lines),
            _ => (HALF, HALF),
        };
        let (h, v) = (u64::from(self.h), u64::from(self.v));
        let (period, count, exists) = match self.control & (BY_H | BY_V) {
            0 => return,
            BY_H => (line, h, h < line),
            BY_V => (line * lines, v * line, v < lines),
            _ => (line * lines, v * line + h, h < line && v < lines),
        };
        if exists {
            let next = after.saturating_sub(self.start) / DOT + 1;
            let wait = (count + period - next % period) % period;
            self.at = self.start + DOT * (next + wait);
        }
    }

    /// Reads $2302 to $2305. A read of $2302 latches all of them.
    pub(crate) fn read(&mut self, register: u16, clock: u64) -> u8 {
        if register == 0x2302 {
            let count = clock.saturating_sub(self.start) / DOT;
            let (h, v) = match self.control & LINEAR {
                0 => (count % DOTS, count / DOTS % self.lines),
                _ => (count % HALF, count / HALF % HALF),
            };
            self.latched = [h as u16, v as u16];
        }
        self.latched[usize::from(register >> 2 & 1)].to_le_bytes()[usize::from(register & 1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the counters reach what they are compared with, for each count alone.
    fn reaches(timer: &mut Timer, clock: u64) -> bool {
        let mut read = |register| u16::from(timer.read(register, clock));
        let h = read(0x2302) | read(0x2303) << 8;
        let v = read(0x2304) | read(0x2305) << 8;
        match timer.control & 3 {
            0 => false,
            1 => h == timer.h,
            2 => v == timer.v && h == 0,
            _ => v == timer.v && h == timer.h,
        }
    }

    #[test]
    fn the_time_of_the_next_interrupt_is_when_the_counters_get_there() {
        let mut seed = 1_u32;
        let mut random = move || {
            seed = seed.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
            seed >> 8
        };
        for round in 0..60 {
            let region = if round % 2 == 0 { Region::Ntsc } else { Region::Pal };
            let mut timer = Timer::new(region);
            let start = u64::from(random() % 1000);
            timer.restart(start);
            timer.write_control((random() as u8) & 0x83, start);
            for register in 0x2212..0x2216 {
                // Often a small number, which is reached soon.
                let high = register & 1 != 0 && round % 3 != 0;
                timer.write_count(register, if high { 0 } else { random() as u8 }, start);
            }
            let after = start + u64::from(random() % 2_000_000);
            timer.find(after);
            let at = timer.at;
            // A whole picture or a whole round of the linear counter is enough for all of them.
            let first = (after - start) / DOT + 1;
            let found = (first..first + HALF * HALF)
                .map(|count| start + DOT * count)
                .find(|&clock| reaches(&mut timer, clock));
            assert_eq!(found.unwrap_or(NEVER), at, "{timer:?}");
        }
    }
}
