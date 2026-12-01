//! The S-RTC, a clock with a battery in a cartridge. One game has it.
//!
//! **All of it is from fullsnes,** "SNES Cart S-RTC". It has what that game sends and reads, and not
//! what each byte means. The chip has two registers of four bits. $2801 is written, and $2800 is read:
//!
//! - **To set the time,** the game sends $E, 4, $D, $E, 0, twelve digits, and $D.
//! - **To read it,** it reads $F, and then thirteen digits, as often as it likes.
//!
//! The digits are the seconds, minutes, hours and day, each with the ones first, then the month (1 to
//! $C), the year (ones first) and the century (9 for 19xx, $A for 20xx). When they are read, the day of
//! the week follows, 0 to 6.
//!
//! **What a game does not do, the chip here does not know:** [`Srtc::unknown`] has the first such
//! command.
//!
//! # Guesses
//!
//! - $E begins a command, $D ends it, and the digit after $E says which one it is. 0 sets the time, as
//!   soon as its twelfth digit is there. 4 does nothing, and any other is unknown. Digits outside
//!   of a command do nothing.
//! - Each $E or $D starts the reading again with $F. All digits after it are of the moment at which
//!   $F was read. While there is a command, reads give 0.
//! - Setting the time also starts a new second.
//! - Day 0 of the week is Sunday, and it follows from the date. Both calendars are the same as ours.
//! - A date that does not exist is the one that follows as many days later. A month of 0 is
//!   January, and one over 12 is December. A clock that was never set has the player's time.
//! - The other four bits are 0. fullsnes says that they may be open bus, and that games
//!   leave them out.
//!
//! # Time
//!
//! **The core has no clock of its own.** Whoever runs it says what time it is for the player when it is
//! turned on, as whole seconds from 1970-01-01 00:00:00 to what their clock shows, without a time
//! zone. From then on, only master clocks count, so that the same run always gives the same result.
//! All calls say at which master clock they are, and time can be left alone for as long as one likes.
#![forbid(unsafe_code)]

use forge_state::{StateIo, Stateful, state_enum};

/// The first year of the century 0, from which days are counted.
const FIRST_YEAR: u64 = 1000;
/// The first one that there is no century for.
const END_YEAR: u64 = FIRST_YEAR + 1600;
const DAY: u64 = 24 * 60 * 60;
/// How many digits are sent, and how many are read.
const SENT: usize = 12;
const READ: usize = 13;
/// How much a battery keeps ([`Srtc::battery`]).
pub const BATTERY: usize = 16;

/// How long a second is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    /// How many parts of a second a clock has, so that all numbers are whole.
    clock: u64,
    second: u64,
}

impl Rate {
    /// 945/44 MHz (SNESdev Wiki, "Timing").
    pub const NTSC: Self = Self { clock: 44, second: 945_000_000 };
    /// 21.281370 MHz (the same).
    pub const PAL: Self = Self { clock: 1, second: 21_281_370 };
}

/// What the next digit that is written is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Transfer {
    /// There is no command, and the time can be read.
    #[default]
    None,
    /// Which command it is.
    Command,
    SetTime,
    /// Nothing, up to the end of the command.
    Ignored,
}
state_enum!(Transfer { None, Command, SetTime, Ignored });

/// All of the chip's state, with its battery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Srtc {
    rate: Rate,
    /// What the clock shows: seconds since the first year.
    shown: u64,
    /// What time it is for the player, from 1970 on. The game cannot change it.
    time: u64,
    /// How far the second is, in parts.
    phase: u64,
    /// Up to when it ran.
    clock: u64,
    transfer: Transfer,
    /// The digits that were sent, or those that are read.
    digits: [u8; READ],
    /// How many of them there were. When they are read, 0 is for $F.
    position: u8,
    /// The first command that is not known, plus 1, or 0.
    unknown: u8,
}

const fn is_leap(year: u64) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

const fn days_in_month(year: u64, month: u64) -> u64 {
    match month {
        2 => 28 + is_leap(year) as u64,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The days from the first year to a date. It only gets a year that has a century, and a month from 1
/// to 12. Any day can follow.
const fn days(year: u64, month: u64, day: u64) -> u64 {
    let mut days = day.saturating_sub(1);
    let mut at = FIRST_YEAR;
    while at < year {
        days += 365 + is_leap(at) as u64;
        at += 1;
    }
    let mut at = 1;
    while at < month {
        days += days_in_month(year, at);
        at += 1;
    }
    days
}

/// The end of the last century, where the clock starts again.
const END: u64 = days(END_YEAR, 1, 1) * DAY;
/// 1970-01-01.
const EPOCH: u64 = days(1970, 1, 1) * DAY;
/// 1000-01-01 was a Wednesday in our calendar.
const FIRST_WEEKDAY: u64 = 3;

impl Srtc {
    /// A clock that was never set. It shows `time` at master clock 0.
    #[must_use]
    pub fn new(time: u64, rate: Rate) -> Self {
        Self {
            rate,
            shown: (EPOCH + time % END) % END,
            time,
            phase: 0,
            clock: 0,
            transfer: Transfer::None,
            digits: [0; READ],
            position: 0,
            unknown: 0,
        }
    }

    /// The reset button. The clock goes on, and a command or a read has to start again.
    pub fn reset(&mut self, clock: u64) {
        self.run_to(clock);
        (self.transfer, self.position) = (Transfer::None, 0);
    }

    /// What its battery keeps: what the clock shows, and the player's time (64 bits each, the lowest
    /// byte first). It stays right until the game sets the time, as it can be put back later.
    #[must_use]
    pub fn battery(&mut self, clock: u64) -> [u8; BATTERY] {
        self.run_to(clock);
        let mut kept = [0; BATTERY];
        kept[..8].copy_from_slice(&self.shown.to_le_bytes());
        kept[8..].copy_from_slice(&self.time.to_le_bytes());
        kept
    }

    /// Puts that back, and moves the clock by the time since then. `time` is what time it is now, at
    /// a master clock. If that is before it was saved, the clock does not move. Returns false, and
    /// changes nothing, if it is no such data.
    pub fn load_battery(&mut self, kept: &[u8], time: u64, clock: u64) -> bool {
        let Ok(kept) = <[u8; BATTERY]>::try_from(kept) else { return false };
        let [shown, saved] =
            [0, 8].map(|at| u64::from_le_bytes(std::array::from_fn(|byte| kept[at + byte])));
        if shown >= END {
            return false;
        }
        let shown = (shown + time.saturating_sub(saved) % END) % END;
        *self = Self { shown, time, clock, ..Self::new(0, self.rate) };
        true
    }

    /// The first digit after $E that is not known as a command, if a game sent one.
    #[must_use]
    pub const fn unknown(&self) -> Option<u8> {
        self.unknown.checked_sub(1)
    }

    /// The master clock up to which it ran. After a state was loaded, it has to be the core's.
    #[must_use]
    pub const fn clock(&self) -> u64 {
        self.clock
    }

    /// Goes on to a master clock. A time before the last one changes nothing.
    pub fn run_to(&mut self, clock: u64) {
        let clocks = clock.saturating_sub(self.clock);
        self.clock += clocks;
        let parts = u128::from(clocks) * u128::from(self.rate.clock) + u128::from(self.phase);
        let second = u128::from(self.rate.second);
        self.phase = (parts % second) as u64;
        let seconds = (parts / second) as u64;
        self.time = self.time.wrapping_add(seconds);
        self.shown = (self.shown + seconds % END) % END;
    }

    /// Reads $2800.
    pub fn read(&mut self, clock: u64) -> u8 {
        if self.transfer != Transfer::None {
            return 0;
        }
        let at = usize::from(self.position);
        self.position = ((at + 1) % (READ + 1)) as u8;
        if at == 0 {
            self.run_to(clock);
            self.digits = self.time_as_digits();
            0xF
        } else {
            self.digits[at - 1]
        }
    }

    /// Writes $2801.
    pub fn write(&mut self, value: u8, clock: u64) {
        let value = value & 0xF;
        self.run_to(clock);
        match (value, self.transfer) {
            (0xD, _) => (self.transfer, self.position) = (Transfer::None, 0),
            (0xE, _) => (self.transfer, self.position) = (Transfer::Command, 0),
            (0, Transfer::Command) => self.transfer = Transfer::SetTime,
            (_, Transfer::Command) => {
                self.transfer = Transfer::Ignored;
                if value != 4 && self.unknown == 0 {
                    self.unknown = value + 1;
                }
            }
            (_, Transfer::SetTime) => {
                self.digits[usize::from(self.position)] = value;
                self.position += 1;
                if usize::from(self.position) == SENT {
                    self.shown = self.digits_as_time();
                    (self.phase, self.transfer) = (0, Transfer::Ignored);
                }
            }
            (_, Transfer::None | Transfer::Ignored) => {}
        }
    }

    fn time_as_digits(&self) -> [u8; READ] {
        let (mut day, second) = (self.shown / DAY, self.shown % DAY);
        let weekday = (day + FIRST_WEEKDAY) % 7;
        let mut year = FIRST_YEAR;
        while day >= 365 + u64::from(is_leap(year)) {
            day -= 365 + u64::from(is_leap(year));
            year += 1;
        }
        let mut month = 1;
        while day >= days_in_month(year, month) {
            day -= days_in_month(year, month);
            month += 1;
        }
        let two = |value: u64| [value % 10, value / 10];
        let [[s0, s1], [m0, m1], [h0, h1], [d0, d1], [y0, y1]] =
            [second % 60, second / 60 % 60, second / 3600, day + 1, year % 100].map(two);
        let century = (year - FIRST_YEAR) / 100;
        [s0, s1, m0, m1, h0, h1, d0, d1, month, y0, y1, century, weekday].map(|digit| digit as u8)
    }

    fn digits_as_time(&self) -> u64 {
        let [s0, s1, m0, m1, h0, h1, d0, d1, month, y0, y1, century, _] =
            self.digits.map(u64::from);
        let year = FIRST_YEAR + century * 100 + (y1 * 10 + y0).min(99);
        let days = days(year, month.clamp(1, 12), d1 * 10 + d0);
        let hours = days * 24 + h1 * 10 + h0;
        ((hours * 60 + m1 * 10 + m0) * 60 + s1 * 10 + s0) % END
    }
}

impl Stateful for Srtc {
    /// All of it but the rate, as the section `SRTC`.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"SRTC", 1, |io, _| {
            let Self { rate, shown, time, phase, clock, transfer, digits, position, unknown } =
                self;
            shown.state(io);
            time.state(io);
            phase.state(io);
            clock.state(io);
            transfer.state(io);
            digits.state(io);
            position.state(io);
            unknown.state(io);
            // A damaged state must not be able to stop the program later.
            if io.loading() {
                *shown %= END;
                *phase %= rate.second;
                digits.iter_mut().for_each(|digit| *digit &= 0xF);
                // While digits are sent, there is always room for the next one.
                let end = if *transfer == Transfer::SetTime { SENT } else { READ + 1 };
                *position %= end as u8;
                *unknown %= 17;
            }
        });
    }
}
