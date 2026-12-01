//! What fullsnes says of the game's sequence and of the digits, "S-RTC Communication". Dates are
//! compared with ones that are known from elsewhere.

use forge_state::{StateIo, Stateful};
use snes_srtc::{BATTERY, Rate, Srtc};

/// 2000-02-28 23:59:58, a Monday.
const TIME: u64 = 951_782_398;
/// A little more and a little less than an NTSC second, in master clocks.
const SECOND: u64 = 21_477_273;

fn set(chip: &mut Srtc, digits: &[u8], clock: u64) {
    for value in [0xE, 4, 0xD, 0xE, 0].iter().chain(digits).chain(&[0xD]) {
        chip.write(*value, clock);
    }
}

/// Reads $F, and then the digits.
fn get(chip: &mut Srtc, clock: u64) -> [u8; 13] {
    assert_eq!(chip.read(clock), 0xF);
    std::array::from_fn(|_| chip.read(clock))
}

#[test]
fn the_time_is_set_and_read_as_the_game_does_it() {
    let mut chip = Srtc::new(0, Rate::NTSC);
    // 1996-12-31 23:59:58, a Tuesday.
    let digits = [8, 5, 9, 5, 3, 2, 1, 3, 12, 6, 9, 9];
    set(&mut chip, &digits, 1000);
    for _ in 0..3 {
        let read = get(&mut chip, 1000);
        assert_eq!((&read[..12], read[12]), (&digits[..], 2));
    }
    // It goes on from when it was set: to the next year, a Wednesday.
    assert_eq!(get(&mut chip, 1000 + SECOND)[0], 9);
    let next = [0, 0, 0, 0, 0, 0, 1, 0, 1, 7, 9, 9, 3];
    assert_eq!(get(&mut chip, 1000 + 2 * SECOND), next);
    assert_eq!(chip.unknown(), None);
}

#[test]
fn the_player_s_time_is_there_before_it_is_set_and_29_february_where_it_exists() {
    let mut chip = Srtc::new(TIME, Rate::NTSC);
    assert_eq!(get(&mut chip, 0), [8, 5, 9, 5, 3, 2, 8, 2, 2, 0, 0, 10, 1]);
    assert_eq!(get(&mut chip, 2 * SECOND), [0, 0, 0, 0, 0, 0, 9, 2, 2, 0, 0, 10, 2]);
    // 1900 had none, as any other century that 400 does not divide.
    set(&mut chip, &[9, 5, 9, 5, 3, 2, 8, 2, 2, 0, 0, 9], 0);
    let clock = chip.clock();
    assert_eq!(get(&mut chip, clock + SECOND)[..12], [0, 0, 0, 0, 0, 0, 1, 0, 3, 0, 0, 9]);
    // 1970-01-01 was a Thursday.
    assert_eq!(get(&mut Srtc::new(0, Rate::PAL), 0), [0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 7, 9, 4]);
}

#[test]
fn a_second_has_the_console_s_clocks_also_over_years_and_however_often_it_runs() {
    // 44 seconds are 945,000,000 clocks, and a PAL second has 21,281,370.
    for (rate, clocks, seconds) in
        [(Rate::NTSC, 945_000_000_u64, 44_u64), (Rate::PAL, 21_281_370, 1)]
    {
        for times in [1, 60, 1_000_000_000] {
            let end = clocks * times;
            let mut once = Srtc::new(TIME, rate);
            once.run_to(end - 1);
            let mut often = once.clone();
            let before = get(&mut once, end - 1);
            often.run_to(end);
            assert_eq!(get(&mut often, end), get(&mut Srtc::new(TIME + seconds * times, rate), 0));
            assert_ne!(get(&mut often, end), before);
        }
        let mut once = Srtc::new(TIME, rate);
        let mut often = once.clone();
        (0..10_000).for_each(|step| often.run_to(step * 98_765));
        once.run_to(9_999 * 98_765);
        assert_eq!(once, often);
        // An earlier time changes nothing.
        often.run_to(5);
        assert_eq!(once, often);
    }
}

#[test]
fn all_dates_are_the_same_again_when_they_are_set() {
    let mut chip = Srtc::new(0, Rate::PAL);
    let mut day = 0;
    while day < 86_400 * 366 * 130 {
        let read = get(&mut Srtc::new(day + 12_345, Rate::PAL), 0);
        assert_eq!(u64::from(read[12]), (day / 86_400 + 4) % 7);
        set(&mut chip, &read[..12], 0);
        assert_eq!(get(&mut chip, 0), read);
        day += 86_400 * 7 + 86_400;
    }
}

#[test]
fn any_digits_can_be_sent_and_read_anywhere() {
    let mut random = 0x1234_5678_u32;
    let mut next = |end: u32| {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random % end
    };
    let mut chip = Srtc::new(TIME, Rate::NTSC);
    let mut clock = 0;
    for _ in 0..200_000 {
        clock += u64::from(next(0x1000_0000));
        match next(6) {
            0 => assert!(chip.read(clock) < 16),
            1 => {
                let digits: [u8; 12] = std::array::from_fn(|_| next(16) as u8);
                set(&mut chip, &digits, clock);
                let read = get(&mut chip, clock);
                let most = [9, 5, 9, 5, 9, 2, 9, 3, 12, 9, 9, 15, 6];
                assert!(read.iter().zip(most).all(|(&digit, most)| digit <= most), "{read:?}");
            }
            2 => chip.reset(clock),
            _ => chip.write(next(256) as u8, clock),
        }
    }
    assert!(chip.unknown().is_some());
}

#[test]
fn other_commands_change_nothing_and_the_first_one_is_known() {
    let mut chip = Srtc::new(TIME, Rate::NTSC);
    let before = get(&mut chip, 0);
    for values in [&[1, 2, 3, 0, 0][..], &[0xE, 4, 1, 2, 0xD], &[0xE, 0, 1, 2, 3, 0xD]] {
        values.iter().for_each(|&value| chip.write(value, 0));
        assert_eq!((get(&mut chip, 0), chip.unknown()), (before, None));
    }
    chip.write(0xE, 0);
    assert_eq!([chip.read(0), chip.read(0)], [0, 0], "there is a command");
    for value in [7, 1, 0xE, 5, 0xD] {
        chip.write(value, 0);
    }
    assert_eq!((get(&mut chip, 0), chip.unknown()), (before, Some(7)));
    // After some digits, a reset starts again with $F.
    let _ = (chip.read(0), chip.read(0), chip.read(0));
    chip.reset(0);
    assert_eq!((get(&mut chip, 0), chip.unknown()), (before, Some(7)));
}

#[test]
fn a_battery_keeps_the_clock_which_goes_on_while_the_console_is_off() {
    let mut chip = Srtc::new(TIME, Rate::NTSC);
    // The game's time is another one than the player's.
    set(&mut chip, &[5, 0, 0, 0, 0, 0, 1, 0, 1, 5, 9, 9], 0);
    let kept = chip.battery(10 * SECOND);
    let mut later = Srtc::new(TIME + 3610, Rate::NTSC);
    assert!(later.load_battery(&kept, TIME + 3610, 77));
    // It was saved at 15 seconds, and then an hour went by.
    assert_eq!(get(&mut later, 77)[..6], [5, 1, 0, 0, 1, 0]);
    // It does not go back, and data that does not fit changes nothing.
    let mut earlier = Srtc::new(5, Rate::NTSC);
    assert!(earlier.load_battery(&kept, 5, 0));
    assert_eq!(get(&mut earlier, 0)[..6], [5, 1, 0, 0, 0, 0]);
    let before = earlier.clone();
    assert!(!earlier.load_battery(&kept[1..], 5, 0) && !earlier.load_battery(&[], 5, 0));
    assert!(!earlier.load_battery(&[0xFF; BATTERY], 5, 0));
    assert_eq!(earlier, before);
    // Any other data can be loaded and run.
    let mut far = kept;
    far[8..].fill(0xFF);
    assert!(earlier.load_battery(&far, u64::MAX, 0));
    earlier.run_to(u64::MAX);
    let _ = get(&mut earlier, u64::MAX);
}

#[test]
fn a_state_goes_on_in_the_same_way_and_a_damaged_one_stops_nothing() {
    let mut chip = Srtc::new(TIME, Rate::PAL);
    for value in [0xE, 9, 0xD, 0xE, 0, 1, 2, 3] {
        chip.write(value, 123_456);
    }
    let save = |chip: &mut Srtc| {
        let mut io = StateIo::save();
        chip.state(&mut io);
        io.into_bytes()
    };
    let state = save(&mut chip);
    let mut other = Srtc::new(0, Rate::PAL);
    let mut io = StateIo::load(state.clone());
    other.state(&mut io);
    assert_eq!((io.failed(), &other), (None, &chip));
    for at in 0..state.len() {
        for value in [0, 1, 0x7F, 0xFF, state[at] ^ 1, state[at] ^ 0x80] {
            let mut bad = state.clone();
            bad[at] = value;
            let mut other = Srtc::new(0, Rate::PAL);
            let mut io = StateIo::load(bad);
            other.state(&mut io);
            if io.failed().is_none() {
                for _ in 0..30 {
                    other.write(5, u64::MAX / 2);
                }
                other.write(0xD, u64::MAX / 2);
                let _ = get(&mut other, u64::MAX);
            }
        }
    }
    // If it changes, the section needs a new version, and the old one still has to be read.
    let mut io = StateIo::probe();
    chip.state(&mut io);
    assert_eq!(io.shape_hash(), 13405023562715513236, "{}", io.shape());
}
