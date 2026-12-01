//! The clock, through its three ports' functions.

use snes_spc7110::{BATTERY, Rate, Rtc4513};

/// Master clocks in a second, rounded up, so that a second is over.
const SECOND: u64 = 21_477_273;
const DAY: u64 = 86_400;
/// 2008-07-14 was a Monday. At 08:15:49 UTC.
const MONDAY: u64 = 1_216_023_349;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }
}

fn read_from(rtc: &mut Rtc4513, register: u8, count: usize, clock: u64) -> Vec<u8> {
    rtc.select(1, clock);
    rtc.write(0xC, clock);
    rtc.write(register, clock);
    let values = (0..count).map(|_| rtc.read(clock)).collect();
    rtc.select(0, clock);
    values
}

fn write_from(rtc: &mut Rtc4513, register: u8, values: &[u8], clock: u64) {
    rtc.select(1, clock);
    rtc.write(0x3, clock);
    rtc.write(register, clock);
    values.iter().for_each(|value| rtc.write(*value, clock));
    rtc.select(0, clock);
}

/// The date and time as "YYMMDD hhmmss w", where the hours can have PM as 4 in the upper digit.
fn shown(rtc: &mut Rtc4513, clock: u64) -> String {
    let digits = read_from(rtc, 0, 13, clock);
    let text = |range: std::ops::RangeInclusive<usize>| -> String {
        range.rev().map(|at| char::from(b'0' + digits[at])).collect()
    };
    format!("{} {} {}", text(6..=11), text(0..=5), digits[12])
}

/// Sets date and time from the same text, without the day of the week.
fn set(rtc: &mut Rtc4513, date: &str, time: &str, clock: u64) {
    let digits: Vec<u8> = format!("{date}{time}").bytes().rev().map(|digit| digit - b'0').collect();
    write_from(rtc, 0, &digits, clock);
}

#[test]
fn a_new_clock_shows_the_time_that_it_was_given() {
    for (time, want) in [
        (0, "700101 000000 3"),
        (MONDAY, "080714 081549 0"),
        // 2000 was a leap year, and the century starts with it.
        (951_782_400, "000229 000000 1"),
        (946_684_799, "991231 235959 4"),
        (946_684_800, "000101 000000 5"),
        // 2026-12-01, a Tuesday.
        (1_796_083_200, "261201 000000 1"),
    ] {
        assert_eq!(shown(&mut Rtc4513::new(time, Rate::NTSC), 0), want);
    }
}

#[test]
fn every_day_of_a_century_follows_the_one_before() {
    let mut rtc = Rtc4513::new(946_684_800, Rate::PAL);
    let (mut year, mut month, mut day) = (0, 1, 1);
    for n in 0..36_525 {
        let want = format!("{year:02}{month:02}{day:02} 000000 {}", (n + 5) % 7);
        assert_eq!(shown(&mut rtc, 0), want);
        let time = 946_684_800 + n * DAY;
        assert_eq!(shown(&mut Rtc4513::new(time, Rate::NTSC), 0), want);
        let last = match month {
            2 if year % 4 == 0 => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        day += 1;
        if day > last {
            (month, day) = (month + 1, 1);
        }
        if month > 12 {
            (year, month) = (year + 1, 1);
        }
        rtc.set_time(time + DAY, 0);
    }
    assert_eq!(shown(&mut rtc, 0), format!("000101 000000 {}", (36_525 + 5) % 7));
}

#[test]
fn a_second_is_a_second_of_master_clocks() {
    for (rate, clocks) in [(Rate::NTSC, 236_250_000), (Rate::PAL, 21_281_370 * 11)] {
        // Both are exactly 11 seconds.
        let mut rtc = Rtc4513::new(MONDAY, rate);
        assert_eq!(shown(&mut rtc, clocks - 1), "080714 081559 0");
        assert_eq!(shown(&mut rtc, clocks), "080714 081600 0");
    }
}

#[test]
fn it_shows_the_same_however_often_it_is_brought_up_to_date() {
    let mut random = Random(1);
    for round in 0..300 {
        let mut late = Rtc4513::new(random.next() >> 30, Rate::NTSC);
        // Any registers, also with a time that cannot be. They are selected, or not.
        let values: Vec<u8> = (0..16).map(|_| random.next() as u8 & 0xF).collect();
        write_from(&mut late, 0, &values, 0);
        if round % 3 != 0 {
            // It runs.
            write_from(&mut late, 0xF, &[values[15] & 4], 0);
        }
        late.select((round % 2) as u8, 0);
        let mut often = late.clone();
        let mut clock = 0;
        for _ in 0..20 {
            for _ in 0..random.below(20) {
                clock += random.next() >> (24 + random.below(40));
                often.run_to(clock);
            }
            late.run_to(clock);
            assert_eq!(often, late, "{values:X?}");
        }
        // A time before the last one changes nothing.
        often.run_to(clock / 2);
        assert_eq!(often, late);
    }
}

#[test]
fn what_is_written_can_be_read_and_the_register_moves_on_and_wraps() {
    let mut rtc = Rtc4513::new(0, Rate::NTSC);
    set(&mut rtc, "950331", "123456", 0);
    assert_eq!(shown(&mut rtc, 0), "950331 123456 3");
    write_from(&mut rtc, 0xC, &[2, 2, 0xF, 4, 7], 0);
    assert_eq!(read_from(&mut rtc, 0xC, 6, 0), [2, 2, 0xF, 4, 7, 5]);
    // Without the calendar, the date's registers are RAM with 4 bits each.
    write_from(&mut rtc, 0xD, &[0], 0);
    write_from(&mut rtc, 6, &[0xF, 0xE, 0xD, 0xC, 0xB, 0xA], 0);
    assert_eq!(read_from(&mut rtc, 6, 6, 0), [0xF, 0xE, 0xD, 0xC, 0xB, 0xA]);
    rtc.run_to(SECOND * 100_000);
    assert_eq!(read_from(&mut rtc, 6, 6, SECOND * 100_000), [0xF, 0xE, 0xD, 0xC, 0xB, 0xA]);
}

#[test]
fn only_a_right_command_after_selecting_it_does_anything() {
    let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
    let before = shown(&mut rtc, 0);
    // Not selected.
    for value in [3, 0, 9] {
        rtc.write(value, 0);
    }
    assert_eq!(rtc.read(0), 0);
    for command in (0..16).filter(|command| ![3, 0xC].contains(command)) {
        rtc.select(1, 0);
        for value in [command, 0, 5] {
            rtc.write(value, 0);
            assert_eq!(rtc.read(0), 0);
        }
        rtc.select(0, 0);
    }
    // Writing while it reads, and the reverse. Selecting it again when it is selected is nothing.
    rtc.select(1, 0);
    rtc.write(0xC, 0);
    assert_eq!(rtc.read(0), 0);
    rtc.write(0, 0);
    rtc.write(5, 0);
    rtc.select(1, 0);
    assert_eq!(rtc.read(0), 9);
    rtc.select(0, 0);
    rtc.select(1, 0);
    rtc.write(0x3, 0);
    rtc.write(0, 0);
    assert_eq!(rtc.read(0), 0);
    rtc.select(0, 0);
    assert_eq!(shown(&mut rtc, 0), before);
}

#[test]
fn twelve_hours_go_from_11_to_12_and_to_1_and_have_am_and_pm() {
    let mut rtc = Rtc4513::new(0, Rate::NTSC);
    write_from(&mut rtc, 0xF, &[0], 0);
    let mut clock = 0;
    for (from, to) in [
        // PM is 4 in the upper digit of the hours.
        (("260630", "115959"), "260630 520000"),
        (("260630", "525959"), "260630 410000"),
        (("260630", "515959"), "260701 120000"),
        (("260630", "125959"), "260630 010000"),
        (("260630", "095959"), "260630 100000"),
    ] {
        set(&mut rtc, from.0, from.1, clock);
        clock += SECOND;
        assert!(shown(&mut rtc, clock).starts_with(to), "{from:?}");
    }
}

#[test]
fn stop_stops_it_and_reset_also_clears_the_seconds_until_it_is_not_selected() {
    let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
    write_from(&mut rtc, 0xF, &[6], 0);
    assert_eq!(shown(&mut rtc, SECOND * 1000), "080714 081549 0");
    // A new time does not move it either.
    rtc.set_time(MONDAY + 5000, SECOND * 1000);
    assert_eq!(shown(&mut rtc, SECOND * 1000), "080714 081549 0");
    let start = SECOND * 1000;
    write_from(&mut rtc, 0xF, &[4], start);
    assert_eq!(shown(&mut rtc, start + SECOND), "080714 081550 0");

    let start = start + SECOND + SECOND / 2;
    rtc.select(1, start);
    for value in [3, 0xF, 0xD] {
        rtc.write(value, start);
    }
    rtc.select(0, start + SECOND * 50);
    assert_eq!(read_from(&mut rtc, 0xF, 1, start + SECOND * 50), [4]);
    assert_eq!(shown(&mut rtc, start + SECOND * 51 - 2), "080714 081500 0");
    assert_eq!(shown(&mut rtc, start + SECOND * 51), "080714 081501 0");
}

#[test]
fn hold_keeps_the_time_and_adds_at_most_one_second_later() {
    for (seconds, want) in [(0, "49"), (1, "50"), (3, "50")] {
        let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
        write_from(&mut rtc, 0xD, &[3], 0);
        let clock = SECOND * seconds;
        assert!(shown(&mut rtc, clock).contains(" 081549 "));
        write_from(&mut rtc, 0xD, &[2], clock);
        assert!(shown(&mut rtc, clock).contains(&format!(" 0815{want} ")), "{seconds}");
    }
}

#[test]
fn adjusting_goes_to_the_nearest_minute() {
    for (from, want) in [
        (("261231", "235929"), "261231 235900"),
        (("261231", "235930"), "270101 000000"),
        (("261231", "120000"), "261231 120000"),
    ] {
        let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
        set(&mut rtc, from.0, from.1, 0);
        write_from(&mut rtc, 0xD, &[0xA], 0);
        assert!(shown(&mut rtc, 0).starts_with(want), "{from:?}");
        assert_eq!(read_from(&mut rtc, 0xD, 1, 0), [2], "the bit is not read");
    }
}

#[test]
fn a_time_that_changes_while_it_is_selected_sets_the_wrap_bits_until_it_is_not() {
    let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
    rtc.select(1, 0);
    rtc.write(0xC, 0);
    rtc.write(0, 0);
    let all: Vec<u8> = (0..16).map(|_| rtc.read(0)).collect();
    let again: Vec<u8> = (0..16).map(|_| rtc.read(SECOND)).collect();
    // 49 seconds became 50.
    assert_eq!((&all[..2], &again[..2]), (&[9, 4][..], &[0, 5][..]));
    for register in 2..16 {
        let wrap = if [3, 5, 7, 9, 0xC].contains(&register) { 8 } else { 0 };
        assert_eq!(all[register] & wrap, 0, "{register:X}");
        assert_eq!(again[register], all[register] | wrap, "{register:X}");
    }
    rtc.select(0, SECOND);
    assert_eq!(read_from(&mut rtc, 3, 1, SECOND), [1]);
}

#[test]
fn lost_time_can_only_be_cleared() {
    let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
    write_from(&mut rtc, 1, &[0xC], 0);
    assert_eq!(read_from(&mut rtc, 1, 1, 0), [4]);
    let mut saved = rtc.battery(0);
    saved[1] |= 8;
    assert!(rtc.load_battery(&saved, MONDAY, 0));
    assert_eq!(read_from(&mut rtc, 1, 1, 0), [0xC]);
    write_from(&mut rtc, 1, &[0xA], 0);
    assert_eq!(read_from(&mut rtc, 1, 1, 0), [0xA]);
    write_from(&mut rtc, 1, &[2], 0);
    assert_eq!(read_from(&mut rtc, 1, 1, 0), [2]);
}

#[test]
fn the_interrupt_flag_comes_at_its_rate_and_goes_at_the_right_time() {
    let flag = |rtc: &mut Rtc4513, clock| read_from(rtc, 0xD, 1, clock)[0] & 4 != 0;
    // Until it is read. How long after the start it is set for each rate.
    for (rate, first) in [(0, SECOND / 64 + 1), (1, SECOND), (2, SECOND * 11), (3, SECOND * 2651)] {
        let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
        write_from(&mut rtc, 0xE, &[rate << 2 | 2], 0);
        assert!(!flag(&mut rtc, first * 9 / 10), "{rate}");
        assert!(flag(&mut rtc, first + SECOND / 200), "{rate}");
        assert!(!flag(&mut rtc, first + SECOND / 200), "{rate}: it was read");
        // The mask keeps it off.
        write_from(&mut rtc, 0xE, &[rate << 2 | 3], first * 2);
        read_from(&mut rtc, 0xD, 1, first * 2);
        assert!(!flag(&mut rtc, first * 9), "{rate}");
    }
    // For 1/128 s.
    let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
    write_from(&mut rtc, 0xE, &[4], 0);
    for second in 1..5 {
        assert!(flag(&mut rtc, SECOND * second + SECOND / 256));
        assert!(flag(&mut rtc, SECOND * second + SECOND / 256), "reading does not clear it");
        assert!(!flag(&mut rtc, SECOND * second + SECOND / 100));
    }
}

#[test]
fn a_new_time_moves_the_clock_by_what_it_did_not_know_of() {
    let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
    // The game sets it to another time, and that stays.
    set(&mut rtc, "950101", "000000", 0);
    let mut clock = SECOND * 10;
    rtc.set_time(MONDAY + 10, clock);
    assert!(shown(&mut rtc, clock).starts_with("950101 000010"));
    // A pause of a day and an hour.
    rtc.set_time(MONDAY + 10 + DAY + 3600, clock);
    assert!(shown(&mut rtc, clock).starts_with("950102 010010"));
    // Fast forward: ten minutes of the console passed in one, so it goes back by nine.
    clock += SECOND * 600;
    rtc.set_time(MONDAY + 10 + DAY + 3600 + 60, clock);
    assert!(shown(&mut rtc, clock).starts_with("950102 010110"));
}

#[test]
fn a_new_time_in_each_frame_does_not_make_the_clock_jump() {
    // The player's clock is a bit slower or faster than the console, and its seconds start in the
    // middle of the console's.
    for (per_mille, start) in [(999, 0), (1000, 500), (1001, 999)] {
        let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
        let mut last = shown(&mut rtc, 0);
        for frame in 1..=20_000u64 {
            let clock = frame * 357_368;
            let milliseconds = start + clock * 1000 / 21_477_273 * per_mille / 1000;
            rtc.set_time(MONDAY + milliseconds / 1000, clock);
            let now = shown(&mut rtc, clock);
            assert!(now >= last, "{now} after {last}");
            last = now;
        }
        let want =
            MONDAY + (start + 20_000 * 357_368 * 1000 / 21_477_273 * per_mille / 1000) / 1000;
        let shows = |time| shown(&mut Rtc4513::new(time, Rate::NTSC), 0) == last;
        assert!((want - 1..=want + 1).any(shows), "{last}");
    }
}

#[test]
fn the_battery_keeps_what_the_game_set_and_the_time_goes_on_without_power() {
    let mut rtc = Rtc4513::new(MONDAY, Rate::NTSC);
    set(&mut rtc, "991231", "235000", 0);
    let saved = rtc.battery(SECOND * 60);
    assert_eq!(saved.len(), BATTERY);
    // An hour later, on another console, which has run for a while.
    let mut other = Rtc4513::new(MONDAY + 3660, Rate::PAL);
    assert!(other.load_battery(&saved, MONDAY + 3660, 12_345));
    assert!(shown(&mut other, 12_345).starts_with("000101 005100"));
    assert!(shown(&mut other, 12_345 + SECOND).starts_with("000101 005101"));
    // The player's clock went back: it stays.
    assert!(other.load_battery(&saved, 5, 99));
    assert!(shown(&mut other, 99).starts_with("991231 235100"));
    assert_eq!(other.battery(99)[..16], saved[..16]);

    let before = other.clone();
    let mut wrong = saved;
    wrong[3] = 0x10;
    for bytes in [&saved[..23], &[], &wrong, &[0; 25]] {
        assert!(!other.load_battery(bytes, MONDAY, 99));
        assert_eq!(other, before);
    }
}
