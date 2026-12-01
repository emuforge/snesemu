//! The RTC-4513, a clock by Epson. The main processor uses it through $4840-$4842 of the SPC7110.
//! Only Tengai Makyou Zero has one, and the chip byte in its header is $F9 (fullsnes).
//!
//! **Sources:** Epson's data sheet,
//! <https://download.epson.eu/pub/electronics-de/quartz/rtc4513.pdf>, has the registers and the
//! names of their bits, and that it knows leap years and adjusts by 30 seconds. It does not say
//! what most bits do. fullsnes' "SPC7110 with RTC-4513 Real Time Clock" has that, the commands and
//! the ports. [`crate`] says how the core gives the time.
//!
//! **Where fullsnes contradicts itself:** it says that STOP stops the clock "while set", and also that
//! 0 stops it. The first one is used. Dark Force's document also has 1 as stopped.
//!
//! **Guesses,** as no source says them:
//! - **A new clock** has the time, with no time lost, in 24-hour mode, with the calendar, and register
//!   E at $F. Dark Force's defaults are 1, $F and 6 for D, E and F, which is a clock that was
//!   never set and is stopped. E is from there.
//! - **Day 0 of the week is Monday.** "Epson suggests 0=Monday as an example" (fullsnes). It just
//!   counts up. The year 0 and each fourth one has a February 29, and 99 is followed by 0.
//! - **A time or date that cannot be** (such as 75 seconds) becomes the nearest one that can be when
//!   it next changes.
//! - **Hours:** in 12-hour mode, midnight is 12 AM. The clock clears the PM bit in 24-hour mode.
//!   Changing between the modes leaves the hours' digits as they are.
//! - **RESET** also starts the second again. STOP stops it where it is. Other writes leave it.
//!   Adjusting by 30 seconds is done at once, and its bit is never read as 1.
//! - **While HOLD is set,** at most one second is kept for later, as fullsnes says. Dark Force
//!   has "time still increments normally". A new time from the core is not kept.
//! - **WRAP** is bit 3 of registers 3, 5, 7, 9 and C (in the data sheet, "fr"). It cannot be written.
//!   7 and 9 have bits of RAM there without the calendar.
//! - **The interrupt flag** is set in the first 1/128 s (7.8 ms) after its time, or until register D
//!   is read. Nothing sets it while MASK is set, and only its 1/64 s and second ones come
//!   while HOLD is. A new time from the core does not set it. No source says that its pin goes
//!   anywhere in the cartridge, so it is no interrupt of the console.
//! - **The ports:** it is always ready. Reading gives bits 0-3, and 0 in the others. With a wrong
//!   command, in the wrong direction and before the first register was chosen, nothing happens, and
//!   reads are 0.

use forge_state::state_enum;

const DAY: i64 = 24 * 60 * 60;
/// The days of 100 years, of which 25 have a leap day.
const CENTURY: i64 = 36_525;
/// 1970-01-01 to 2000-01-01.
const DAYS_1970_TO_2000: i64 = 10_957;

/// The size of [`Rtc4513::battery`].
pub const BATTERY: usize = 24;

// The registers.
const SECONDS: usize = 0;
const MINUTES: usize = 2;
const HOURS: usize = 4;
const DAYS: usize = 6;
const MONTHS: usize = 8;
const YEARS: usize = 10;
const WEEK: usize = 12;
const CONTROL_D: usize = 13;
const CONTROL_E: usize = 14;
const CONTROL_F: usize = 15;

/// Bits of the registers.
mod bit {
    /// Register 1: the time was lost.
    pub const LOST: u8 = 8;
    /// Register 5.
    pub const PM: u8 = 4;
    /// Register D.
    pub const ADJUST: u8 = 8;
    pub const FLAG: u8 = 4;
    pub const CALENDAR: u8 = 2;
    pub const HOLD: u8 = 1;
    /// Register E.
    pub const UNTIL_READ: u8 = 2;
    pub const MASK: u8 = 1;
    /// Register F.
    pub const TEST: u8 = 8;
    pub const HOURS_24: u8 = 4;
    pub const STOP: u8 = 2;
    pub const RESET: u8 = 1;
}

/// How fast the console's master clock is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    /// How many parts of a second a clock has. They are small enough that all numbers are whole.
    clock: u32,
    /// How many of them 1/128 s has.
    tick: u32,
}

impl Rate {
    /// 945/44 MHz (SNESdev Wiki, "Timing", as in the Cx4's crate).
    pub const NTSC: Self = Self { clock: 11 * 128, tick: 236_250_000 };
    /// 21.281370 MHz (the same).
    pub const PAL: Self = Self { clock: 128, tick: 21_281_370 };

    const fn second(self) -> u64 {
        self.tick as u64 * 128
    }
}

/// What the next byte at $4841 is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Transfer {
    /// Nothing: it is not selected, or the command was wrong.
    #[default]
    Off,
    Command,
    /// The first register, to write or to read from there.
    WriteFrom,
    ReadFrom,
    Write,
    Read,
}

/// All of the clock's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rtc4513 {
    rate: Rate,
    /// The registers 0 to F as they were written, with 4 bits each.
    registers: [u8; 16],
    /// How far the second is, in parts.
    phase: u64,
    /// What time it is for the player, and how far that second is. It also goes on when the clock
    /// is stopped, and the game cannot change it.
    time: u64,
    time_phase: u64,
    /// Up to when it ran.
    clock: u64,
    selected: bool,
    transfer: Transfer,
    index: u8,
    /// WRAP: the time changed while it is selected.
    changed: bool,
    /// The second that ended while HOLD was set.
    held: bool,
    /// The interrupt flag, when it stays until it is read.
    flag: bool,
}

/// The days before a year of a century, 0 to 99.
const fn days_before_year(year: i64) -> i64 {
    year * 365 + (year + 3) / 4
}

const fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 => 28 + (year % 4 == 0) as i64,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Rtc4513 {
    /// A clock that was never set. It shows `time` at master clock 0: whole seconds from 1970-01-01
    /// 00:00:00 to what the player's clock shows, without a time zone. From 2100-03-01 on, its
    /// date is wrong, as it would be in the chip.
    #[must_use]
    pub fn new(time: u64, rate: Rate) -> Self {
        let mut rtc = Self {
            rate,
            registers: [0; 16],
            phase: 0,
            time,
            time_phase: 0,
            clock: 0,
            selected: false,
            transfer: Transfer::Off,
            index: 0,
            changed: false,
            held: false,
            flag: false,
        };
        rtc.registers[CONTROL_D] = bit::CALENDAR;
        rtc.registers[CONTROL_E] = 0xF;
        rtc.registers[CONTROL_F] = bit::HOURS_24;
        let (days, second) = (time / DAY as u64, time % DAY as u64);
        rtc.set_second_of_day(second as i64);
        let days = days as i64;
        rtc.set_day((days - DAYS_1970_TO_2000).rem_euclid(CENTURY));
        // 1970-01-01 was a Thursday.
        rtc.registers[WEEK] = ((days + 3) % 7) as u8;
        rtc
    }

    /// Says what time it is for the player at a master clock, as in [`Rtc4513::new`]. The clock
    /// moves by as much as this differs from the time that it had so far, and the difference that
    /// the game has set stays. **A difference of one second or none is ignored,** as two clocks with whole
    /// seconds can always differ that much. A clock that is stopped does not move.
    pub fn set_time(&mut self, time: u64, clock: u64) {
        self.run_to(clock);
        if time.abs_diff(self.time) > 1 {
            let difference = i128::from(time) - i128::from(self.time);
            (self.time, self.time_phase) = (time, 0);
            if self.runs() && self.registers[CONTROL_D] & bit::HOLD == 0 {
                self.move_by(difference);
            }
        }
    }

    /// What its battery keeps: the 16 registers, and the player's time (64 bits, the lowest byte
    /// first).
    #[must_use]
    pub fn battery(&mut self, clock: u64) -> [u8; BATTERY] {
        self.run_to(clock);
        let mut saved = [0; BATTERY];
        saved[..16].copy_from_slice(&self.registers);
        saved[16..].copy_from_slice(&self.time.to_le_bytes());
        saved
    }

    /// Puts back what [`Rtc4513::battery`] gave, and moves the clock by the time since then. `time`
    /// is what time it is now, as in [`Rtc4513::new`], at a master clock. If that is before it was
    /// saved, the clock does not move. Returns false, and changes nothing, if it is no such data.
    pub fn load_battery(&mut self, saved: &[u8], time: u64, clock: u64) -> bool {
        let Some((registers, saved_time)) = saved.split_first_chunk::<16>() else { return false };
        let Ok(saved_time) = saved_time.try_into().map(u64::from_le_bytes) else { return false };
        if registers.iter().any(|&register| register > 0xF) {
            return false;
        }
        *self = Self { registers: *registers, time, clock, ..Self::new(0, self.rate) };
        self.deselect();
        if self.runs() && self.registers[CONTROL_D] & bit::HOLD == 0 {
            self.move_by(i128::from(time.saturating_sub(saved_time)));
        }
        true
    }

    /// The master clock up to which it ran.
    pub(crate) const fn clock(&self) -> u64 {
        self.clock
    }

    /// Goes on to a master clock. All calls that have a time do this first, so it can be left alone for
    /// as long as one likes. A time before the last one changes nothing.
    pub fn run_to(&mut self, clock: u64) {
        let clocks = clock.saturating_sub(self.clock);
        if clocks == 0 {
            return;
        }
        self.clock = clock;
        let second = u128::from(self.rate.second());
        let parts = u128::from(clocks) * u128::from(self.rate.clock);
        let total = u128::from(self.time_phase) + parts;
        self.time = self.time.saturating_add((total / second) as u64);
        self.time_phase = (total % second) as u64;
        if !self.runs() {
            return;
        }
        let total = u128::from(self.phase) + parts;
        let seconds = (total / second) as i64;
        self.set_flag(total, seconds);
        self.phase = (total % second) as u64;
        if self.registers[CONTROL_D] & bit::HOLD == 0 {
            self.move_by(seconds.into());
        } else {
            self.held |= seconds > 0;
        }
    }

    /// $4840: bit 0 selects it.
    pub fn select(&mut self, value: u8, clock: u64) {
        self.run_to(clock);
        let selected = value & 1 != 0;
        if selected != self.selected {
            if selected {
                (self.selected, self.transfer) = (true, Transfer::Command);
            } else {
                self.deselect();
            }
        }
    }

    /// Reads $4841.
    pub fn read(&mut self, clock: u64) -> u8 {
        self.run_to(clock);
        if self.transfer != Transfer::Read {
            return 0;
        }
        let value = self.register(usize::from(self.index));
        if usize::from(self.index) == CONTROL_D {
            self.flag = false;
        }
        self.index = (self.index + 1) & 0xF;
        value
    }

    /// Writes $4841. Only bits 0-3 matter.
    pub fn write(&mut self, value: u8, clock: u64) {
        self.run_to(clock);
        let value = value & 0xF;
        self.transfer = match (self.transfer, value) {
            (Transfer::Command, 0x3) => Transfer::WriteFrom,
            (Transfer::Command, 0xC) => Transfer::ReadFrom,
            (Transfer::Command, _) => Transfer::Off,
            (from @ (Transfer::WriteFrom | Transfer::ReadFrom), _) => {
                self.index = value;
                if from == Transfer::WriteFrom { Transfer::Write } else { Transfer::Read }
            }
            (Transfer::Write, _) => {
                self.set_register(usize::from(self.index), value);
                self.index = (self.index + 1) & 0xF;
                Transfer::Write
            }
            (other, _) => other,
        };
    }

    /// What ends with the transfer: RESET, TEST and WRAP are cleared (fullsnes).
    fn deselect(&mut self) {
        (self.selected, self.transfer, self.changed) = (false, Transfer::Off, false);
        self.registers[CONTROL_F] &= !(bit::RESET | bit::TEST);
    }

    /// Whether neither STOP nor RESET is set.
    const fn runs(&self) -> bool {
        self.registers[CONTROL_F] & (bit::STOP | bit::RESET) == 0
    }

    /// Whether bit 3 of a register is WRAP.
    const fn has_wrap(&self, register: usize) -> bool {
        match register {
            3 | 5 | 12 => true,
            7 | 9 => self.registers[CONTROL_D] & bit::CALENDAR != 0,
            _ => false,
        }
    }

    fn register(&self, register: usize) -> u8 {
        let value = self.registers[register];
        if self.has_wrap(register) {
            value & 7 | u8::from(self.changed) << 3
        } else if register == CONTROL_D && self.interrupts() {
            value | bit::FLAG
        } else {
            value
        }
    }

    fn set_register(&mut self, register: usize, value: u8) {
        let old = self.registers[register];
        self.registers[register] = match register {
            // It can only be cleared.
            1 => value & !bit::LOST | value & old & bit::LOST,
            CONTROL_D => value & (bit::CALENDAR | bit::HOLD),
            _ if self.has_wrap(register) => value & 7,
            _ => value,
        };
        match register {
            CONTROL_D => {
                if value & bit::ADJUST != 0 {
                    let second = self.second_of_day() % 60;
                    self.move_by(i128::from(if second >= 30 { 60 - second } else { -second }));
                }
                if value & bit::HOLD == 0 && std::mem::take(&mut self.held) {
                    self.move_by(1);
                }
            }
            CONTROL_F if value & bit::RESET != 0 => {
                self.phase = 0;
                self.registers[SECONDS] = 0;
                self.registers[SECONDS + 1] &= bit::LOST;
            }
            _ => {}
        }
    }

    /// The interrupt flag as it is read.
    fn interrupts(&self) -> bool {
        let control = self.registers[CONTROL_E];
        if control & bit::MASK != 0 {
            return false;
        }
        if control & bit::UNTIL_READ != 0 {
            return self.flag;
        }
        let tick = self.phase / u64::from(self.rate.tick);
        let second = self.second_of_day();
        match control >> 2 {
            0 => tick & 1 == 0,
            1 => tick == 0,
            2 => tick == 0 && second % 60 == 0,
            _ => tick == 0 && second % 3600 == 0,
        }
    }

    /// Sets the flag that stays until it is read, if its time comes before `total`, which is the new
    /// phase with the seconds that end.
    fn set_flag(&mut self, total: u128, seconds: i64) {
        let control = self.registers[CONTROL_E];
        if control & bit::MASK != 0 || control & bit::UNTIL_READ == 0 {
            return;
        }
        let half = u128::from(self.rate.tick) * 2;
        let holds = self.registers[CONTROL_D] & bit::HOLD != 0;
        let second = self.second_of_day();
        self.flag |= match control >> 2 {
            0 => total / half != u128::from(self.phase) / half,
            1 => seconds > 0,
            2 => !holds && seconds >= 60 - second % 60,
            _ => !holds && seconds >= 3600 - second % 3600,
        };
    }

    /// A number with two digits, of which the upper one has some bits.
    fn number(&self, register: usize, upper: u8) -> i64 {
        let [ones, tens] = [self.registers[register], self.registers[register + 1] & upper];
        i64::from(ones.min(9)) + i64::from(tens) * 10
    }

    /// The same for writing. The upper digit's other bits stay.
    fn set_number(&mut self, register: usize, upper: u8, number: i64) {
        self.registers[register] = (number % 10) as u8;
        let tens = &mut self.registers[register + 1];
        *tens = *tens & !upper | (number / 10) as u8;
    }

    fn second_of_day(&self) -> i64 {
        let (second, minute) = (self.number(SECONDS, 7).min(59), self.number(MINUTES, 7).min(59));
        let hour = self.number(HOURS, 3);
        let hour = if self.registers[CONTROL_F] & bit::HOURS_24 != 0 {
            hour.min(23)
        } else {
            let afternoon = self.registers[HOURS + 1] & bit::PM != 0;
            hour.min(12) % 12 + if afternoon { 12 } else { 0 }
        };
        (hour * 60 + minute) * 60 + second
    }

    fn set_second_of_day(&mut self, second: i64) {
        self.set_number(SECONDS, 7, second % 60);
        self.set_number(MINUTES, 7, second / 60 % 60);
        let hour = second / 3600;
        self.registers[HOURS + 1] = 0;
        if self.registers[CONTROL_F] & bit::HOURS_24 != 0 {
            self.set_number(HOURS, 3, hour);
        } else {
            self.set_number(HOURS, 3, (hour + 11) % 12 + 1);
            self.registers[HOURS + 1] |= if hour >= 12 { bit::PM } else { 0 };
        }
    }

    /// The date as a day of its century.
    fn day(&self) -> i64 {
        let year = self.number(YEARS, 15).min(99);
        let month = self.number(MONTHS, 1).clamp(1, 12);
        let day = self.number(DAYS, 3).clamp(1, days_in_month(year, month));
        let months: i64 = (1..month).map(|month| days_in_month(year, month)).sum();
        days_before_year(year) + months + day - 1
    }

    fn set_day(&mut self, mut day: i64) {
        // Each four years start with the leap year, so this is exact.
        let year = day * 4 / (365 * 4 + 1);
        day -= days_before_year(year);
        let mut month = 1;
        while day >= days_in_month(year, month) {
            day -= days_in_month(year, month);
            month += 1;
        }
        self.set_number(YEARS, 15, year);
        self.set_number(MONTHS, 1, month);
        self.set_number(DAYS, 3, day + 1);
    }

    /// Moves the time by seconds, forward or back, and with it the date and the day of the week. It
    /// is the same in any number of pieces that all go the same way.
    fn move_by(&mut self, seconds: i128) {
        if seconds == 0 {
            return;
        }
        self.changed |= self.selected;
        let total = i128::from(self.second_of_day()) + seconds;
        let days = total.div_euclid(DAY.into());
        self.set_second_of_day(total.rem_euclid(DAY.into()) as i64);
        if days == 0 {
            return;
        }
        let week = i128::from(self.registers[WEEK] & 7) + days;
        self.registers[WEEK] = week.rem_euclid(7) as u8;
        if self.registers[CONTROL_D] & bit::CALENDAR != 0 {
            let day = i128::from(self.day()) + days;
            self.set_day(day.rem_euclid(CENTURY.into()) as i64);
        }
    }
}

state_enum!(Transfer { Off, Command, WriteFrom, ReadFrom, Write, Read });

impl forge_state::Stateful for Rtc4513 {
    /// All of it but the rate.
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let Self {
            rate,
            registers,
            phase,
            time,
            time_phase,
            clock,
            selected,
            transfer,
            index,
            changed,
            held,
            flag,
        } = self;
        registers.state(io);
        phase.state(io);
        time.state(io);
        time_phase.state(io);
        clock.state(io);
        selected.state(io);
        transfer.state(io);
        index.state(io);
        changed.state(io);
        held.state(io);
        flag.state(io);
        // A damaged state must not be able to stop the program later.
        if io.loading() {
            registers.iter_mut().for_each(|register| *register &= 0xF);
            *phase %= rate.second();
            *time_phase %= rate.second();
            *index &= 0xF;
        }
    }
}
