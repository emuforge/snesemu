//! The registers, byte by byte.

mod common;
use common::{Console, Random};
use forge_state::{StateIo, Stateful};
use snes_dsp1::{COMMANDS, DATA_ROM_TEST, Dsp1, IDLE, Port, Support, UNANSWERED, Wiring, command};

/// Ready, for one byte.
const READY_COMMAND: u8 = 0x84;
/// Ready, for a low byte.
const READY_LOW: u8 = 0x80;
/// Ready, for a high byte.
const READY_HIGH: u8 = 0x90;
const FAR: u64 = 1_000;

#[test]
fn a_command_goes_through_its_bytes_in_order() {
    let mut chip = Dsp1::new();
    let mut t = 0;
    assert_eq!(chip.read(Port::Status, t), READY_COMMAND);
    chip.write(Port::Data, 0x00, t);
    for [low, high] in [[0x00, 0x40], [0x34, 0x12]] {
        t += FAR;
        assert_eq!(chip.read(Port::Status, t), READY_LOW);
        chip.write(Port::Data, low, t);
        assert_eq!(chip.read(Port::Status, t), READY_HIGH, "half a value keeps it ready");
        chip.write(Port::Data, high, t);
        assert_eq!(chip.read(Port::Status, t), 0x00, "busy");
    }
    t += FAR;
    assert_eq!(chip.read(Port::Status, t), READY_LOW);
    assert_eq!(chip.read(Port::Data, t), 0x1A, "$4000 * $1234 / 2^15 = $091A");
    assert_eq!(chip.read(Port::Status, t), READY_HIGH);
    assert_eq!(chip.read(Port::Data, t), 0x09);
    t += FAR;
    assert_eq!(chip.read(Port::Status, t), READY_COMMAND);
}

#[test]
fn every_command_takes_and_gives_as_many_values_as_its_entry_says() {
    for entry in COMMANDS.iter().filter(|entry| entry.support != Support::Missing) {
        let mut c = Console::new();
        c.write(entry.opcode);
        for _ in entry.input_cycles {
            c.wait();
            assert_eq!(c.chip.read(Port::Status, c.clock), READY_LOW, "{entry:?}");
            c.write_word(0x0123);
        }
        for _ in entry.output_cycles {
            c.wait();
            assert_eq!(c.chip.read(Port::Status, c.clock), READY_LOW, "{entry:?}");
            c.read_word();
        }
        c.wait();
        assert_eq!(c.chip.read(Port::Status, c.clock), READY_COMMAND, "{entry:?}");
        assert_eq!(c.read(), IDLE);
    }
}

#[test]
fn a_command_in_the_middle_of_another_ones_inputs_is_an_input() {
    let mut c = Console::new();
    c.write(0x00);
    c.write_word(0x4000);
    // It is meant as a rotation, and is the low byte of the second input.
    c.write(0x0C);
    c.write(0x00);
    assert_eq!(c.read_word(), 0x0006);
    assert!(!c.chip.log().was_sent(0x0C));
    assert_eq!(c.command(0x00, &[0x4000, 0x0100]), [0x0080]);
}

#[test]
fn a_write_during_the_outputs_counts_as_reading_one() {
    let mut c = Console::new();
    let [_, y]: [i16; 2] = c.command(0x0C, &[0x1234, 1000, -2000]);
    c.command::<0>(0x0C, &[0x1234, 1000, -2000]);
    c.write_word(0x1C1C);
    assert_eq!(c.read_word(), y);
    c.wait();
    assert_eq!(c.chip.read(Port::Status, c.clock), READY_COMMAND);
}

#[test]
fn a_read_where_an_input_is_expected_is_an_input() {
    let mut c = Console::new();
    c.write(0x00);
    c.write_word(0x4000);
    assert_eq!(c.read_word(), 0x4000, "DR still has the first input");
    assert_eq!(c.read_word(), 0x2000, "$4000 * $4000 / 2^15");
}

#[test]
fn reading_too_much_gives_the_idle_value_and_starts_nothing() {
    let mut c = Console::new();
    c.command::<1>(0x00, &[3, 4]);
    let log = c.chip.log().clone();
    for _ in 0..100 {
        assert_eq!(c.read(), IDLE);
        c.wait();
        assert_eq!(c.chip.read(Port::Status, c.clock), READY_COMMAND);
    }
    assert_eq!(*c.chip.log(), log);
    assert_eq!(c.command(0x00, &[0x4000, 0x0100]), [0x0080]);
}

#[test]
fn a_new_chip_gives_the_idle_value() {
    assert_eq!(Console::new().read(), IDLE);
}

#[test]
fn a_byte_that_is_no_command_does_nothing_and_is_in_the_log() {
    for byte in (0..=u8::MAX).filter(|&b| command(b).is_none() && b != DATA_ROM_TEST) {
        let mut c = Console::new();
        c.write(byte);
        c.wait();
        assert_eq!(c.chip.read(Port::Status, c.clock), READY_COMMAND, "{byte}");
        assert_eq!(c.chip.log().was_sent(byte), byte != IDLE, "{byte}");
        assert_eq!(c.chip.log().not_answered().next(), Some(byte).filter(|&b| b != IDLE));
        assert_eq!(c.chip.log().first_missing, None);
        assert_eq!(c.command(0x00, &[0x4000, 0x0100]), [0x0080], "{byte}");
    }
}

#[test]
fn a_missing_command_is_named_gives_zero_and_never_makes_a_game_wait() {
    let missing = COMMANDS.iter().filter(|entry| entry.support == Support::Missing);
    for opcode in missing.map(|entry| entry.opcode).chain([DATA_ROM_TEST]) {
        let mut c = Console::new();
        c.write(opcode);
        // Not one of these is taken as a command, whatever it is.
        for byte in 0..=u8::MAX {
            assert_eq!(c.chip.read(Port::Status, c.clock) & 0x80, 0x80);
            c.chip.write(Port::Data, byte, c.clock);
        }
        for _ in 0..5_000 {
            assert_eq!(c.chip.read(Port::Data, c.clock), UNANSWERED);
            assert_eq!(c.chip.read(Port::Status, c.clock) & 0x80, 0x80);
        }
        assert_eq!(c.chip.log().first_missing, Some(opcode));
        assert_eq!(c.chip.log().sent.map(u64::count_ones).iter().sum::<u32>(), 1);
        assert!(command(opcode).is_none() || c.chip.log().not_answered().eq([opcode]));
        // The first write after a read is the next command.
        assert_eq!(c.command(0x00, &[0x4000, 0x0100]), [0x0080]);
        assert!(c.chip.log().was_sent(0x00));
    }
}

#[test]
fn the_data_rom_test_is_not_in_the_table_and_sends_nothing() {
    assert_eq!(command(DATA_ROM_TEST), None);
    let mut c = Console::new();
    c.write(DATA_ROM_TEST);
    assert!((0..4096).all(|_| c.read() == UNANSWERED));
}

#[test]
fn a_value_is_there_exactly_when_the_cycles_have_passed_and_not_before() {
    for entry in COMMANDS.iter().filter(|entry| entry.support != Support::Missing) {
        let mut chip = Dsp1::new();
        let mut t = 12_345;
        let check = |chip: &mut Dsp1, t: &mut u64, cycles: u16| {
            let done = *t + u64::from(cycles) * 21_477_272 / 8_192_000;
            assert_eq!(chip.next_event(), Some(done));
            assert_eq!(chip.read(Port::Status, done - 1) & 0x80, 0, "{entry:?}");
            assert_eq!(chip.read(Port::Status, done) & 0x80, 0x80, "{entry:?}");
            assert_eq!(chip.next_event(), None);
            *t = done;
        };
        chip.write(Port::Data, entry.opcode, t);
        check(&mut chip, &mut t, 6);
        for &cycles in entry.input_cycles {
            chip.write(Port::Data, 1, t);
            chip.write(Port::Data, 2, t);
            check(&mut chip, &mut t, cycles);
        }
        for &cycles in entry.output_cycles {
            chip.read(Port::Data, t);
            chip.read(Port::Data, t);
            check(&mut chip, &mut t, cycles);
        }
    }
}

#[test]
fn a_value_that_comes_too_early_is_counted_and_moves_nothing() {
    let mut c = Console::new();
    c.write(0x00);
    c.write_word(0x4000);
    c.write_word(0x0100);
    let now = c.clock;
    assert_eq!(c.chip.read(Port::Data, now), 0x00);
    assert_eq!(c.chip.read(Port::Data, now), 0x01, "still the last input");
    c.chip.write(Port::Data, 0x55, now);
    c.chip.write(Port::Data, 0x55, now);
    assert_eq!(c.chip.log().too_early, 2);
    assert_eq!(c.read_word(), 0x0080);
}

#[test]
fn a_command_written_as_sixteen_bits_is_one_command() {
    let mut chip = Dsp1::new();
    // $000C, eight master clocks apart. The second byte comes while the chip is busy.
    chip.write(Port::Data, 0x0C, 0);
    chip.write(Port::Data, 0x00, 8);
    assert!(chip.log().was_sent(0x0C));
    assert!(!chip.log().was_sent(0x00));
    assert_eq!(chip.read(Port::Status, FAR), READY_LOW);
}

#[test]
fn a_reset_ends_a_command_and_keeps_the_log() {
    let mut c = Console::new();
    c.write(0x0C);
    c.write(0x12);
    c.chip.reset(c.clock);
    assert!(c.chip.log().was_sent(0x0C));
    c.chip.clear_log();
    assert_eq!(c.chip, Dsp1::new());
}

/// One random access. Commands that are there come often, so that all parts are reached.
fn access(chip: &mut Dsp1, random: &mut Random, t: u64) -> u8 {
    let n = random.next();
    let byte = match n >> 8 & 3 {
        0 => (n >> 16) as u8,
        _ => COMMANDS[(n >> 16) as usize % COMMANDS.len()].opcode,
    };
    match n & 7 {
        0 => chip.read(Port::Status, t),
        1 => {
            chip.write(Port::Status, byte, t);
            0
        }
        2..=4 => chip.read(Port::Data, t),
        _ => {
            chip.write(Port::Data, byte, t);
            0
        }
    }
}

#[test]
fn random_accesses_never_panic_and_a_copy_does_the_same_as_the_chip() {
    let mut random = Random(3);
    let mut chip = Dsp1::new();
    let mut t = 0;
    for round in 0..500_000 {
        let pace = if round % 2_000 < 1_000 { 16 } else { 600 };
        t += random.next() % pace;
        let mut copy = chip.clone();
        let mut same = Random(random.0);
        let got = access(&mut chip, &mut random, t);
        assert_eq!(access(&mut copy, &mut same, t), got);
        assert_eq!(copy, chip);
        if random.next().is_multiple_of(5_000) {
            chip.reset(t);
        }
    }
    let there = COMMANDS.iter().filter(|entry| entry.support != Support::Missing);
    assert!(there.clone().all(|entry| chip.log().was_sent(entry.opcode)));
}

fn save(chip: &mut Dsp1) -> Vec<u8> {
    let mut io = StateIo::save();
    chip.state(&mut io);
    io.into_bytes()
}

fn load(chip: &mut Dsp1, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    chip.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}

#[test]
fn a_loaded_chip_fits_its_time_and_goes_on_as_the_one_that_was_saved() {
    let mut random = Random(6);
    let mut chip = Dsp1::new();
    // It has an older state.
    let mut old = Dsp1::new();
    let mut busy = 0;
    let mut t = 0;
    for round in 0..40_000 {
        let pace = if round % 2_000 < 1_000 { 16 } else { 600 };
        t += random.next() % pace;
        access(&mut chip, &mut random, t);
        busy += u32::from(chip.next_event().is_some());
        let state = save(&mut chip);
        let mut new = Dsp1::new();
        let (mut plain, mut later) = (chip.clone(), t);
        for loaded in [&mut new, &mut old] {
            load(loaded, &state).unwrap();
            assert!(loaded.fits(t));
            assert_eq!(*loaded, plain);
        }
        for _ in 0..5 {
            later += random.next() % pace;
            let mut same = [Random(random.0), Random(random.0)];
            let got = access(&mut plain, &mut random, later);
            for (loaded, random) in [&mut new, &mut old].into_iter().zip(&mut same) {
                assert_eq!(access(loaded, random, later), got);
                assert_eq!(*loaded, plain);
            }
        }
    }
    assert!(busy > 5_000, "{busy}");
}

#[test]
fn a_damaged_state_is_refused_or_works() {
    let mut random = Random(7);
    let (mut refused, mut not_now, mut worked) = (0, 0, 0);
    let mut chip = Dsp1::new();
    let mut t = 1 << 30;
    for _ in 0..200 {
        for _ in 0..random.next() % 20 {
            t += random.next() % 400;
            access(&mut chip, &mut random, t);
        }
        let state = save(&mut chip);
        for at in 0..state.len() {
            assert!(load(&mut Dsp1::new(), &state[..at]).is_err(), "{at}");
            for value in [0, 1, 2, 3, 0x18, 0x80, 0xFF, random.next() as u8] {
                let mut damaged = state.clone();
                damaged[at] = value;
                let mut chip = Dsp1::new();
                if load(&mut chip, &damaged).is_err() {
                    refused += 1;
                } else if !chip.fits(t) {
                    not_now += 1;
                } else {
                    worked += 1;
                    let mut console = Console { chip, clock: t };
                    for _ in 0..20 {
                        console.wait();
                        assert!(console.clock < t + 100_000);
                        access(&mut console.chip, &mut random, console.clock);
                    }
                }
            }
        }
    }
    assert!(refused > 1000 && not_now > 100 && worked > 1000, "{refused}, {not_now}, {worked}");
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Dsp1::new().state(&mut io);
    assert_eq!(io.shape_hash(), 16648028819559896420, "{}", io.shape());
}

#[test]
fn times_at_the_end_of_the_range_do_not_panic() {
    let mut chip = Dsp1::new();
    let mut random = Random(4);
    for _ in 0..10_000 {
        access(&mut chip, &mut random, u64::MAX);
    }
}

#[test]
fn running_late_is_the_same_as_clock_by_clock_and_nothing_changes_before_the_next_event() {
    let mut random = Random(5);
    let mut late = Dsp1::new();
    let mut exact = Dsp1::new();
    let mut t = 0;
    for _ in 0..20_000 {
        let until = t + random.next() % 400;
        while t < until {
            let before = exact.clone();
            t += 1;
            exact.run_to(t);
            if before.next_event().is_none_or(|event| t < event) {
                assert_eq!(exact, before, "something changed before the next event");
            }
        }
        let mut same = Random(random.0);
        let got = access(&mut late, &mut random, t);
        assert_eq!(access(&mut exact, &mut same, t), got);
        assert_eq!(exact, late);
        assert!(!late.irq());
    }
}

#[test]
fn each_wiring_has_its_registers_where_they_are_described_or_games_use_them() {
    use Wiring::{HiRom00To0F, HiRom00To1F, LargeLoRom, LoRom20, LoRom30};
    let wirings = [
        (LoRom30, &[(0x30, 0x3F)][..], [0x8000, 0xBFFF, 0xC000, 0xFFFF]),
        (LoRom20, &[(0x20, 0x3F)][..], [0x8000, 0xBFFF, 0xC000, 0xFFFF]),
        (LargeLoRom, &[(0x60, 0x60)][..], [0x0000, 0x3FFF, 0x4000, 0x7FFF]),
        (HiRom00To1F, &[(0x00, 0x1F)][..], [0x6000, 0x6FFF, 0x7000, 0x7FFF]),
        (HiRom00To0F, &[(0x00, 0x0F), (0x20, 0x2F)][..], [0x6000, 0x6FFF, 0x7000, 0x7FFF]),
    ];
    for (wiring, banks, [data, data_end, status, status_end]) in wirings {
        for bank in 0..=0xFFu32 {
            let here = banks.iter().any(|&(first, last)| (first..=last).contains(&(bank & 0x7F)));
            for offset in (0..=0xFFFF).step_by(0x800).flat_map(|n| [n, n + 0x7FF]) {
                let expected = match offset {
                    _ if !here => None,
                    n if (data..=data_end).contains(&n) => Some(Port::Data),
                    n if (status..=status_end).contains(&n) => Some(Port::Status),
                    _ => None,
                };
                assert_eq!(wiring.port(bank << 16 | offset), expected, "{wiring:?} {bank:X}");
            }
        }
    }
}
