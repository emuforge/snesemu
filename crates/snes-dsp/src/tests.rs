//! Compares each shortcut with the exact steps, and loaded states with what was saved, from random
//! states.

use forge_state::{StateIo, Stateful};

use crate::access::{Access, Pages};
use crate::dsp::{Dsp, KOFF, KON, Memory, PMON, RAM_SIZE};
use crate::run::BLOCK;

type Ram = Box<[u8; RAM_SIZE]>;

/// Numbers that look random, and are the same each time.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 24) as u32
    }
    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }
    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
    fn one_in(&mut self, chance: u32) -> bool {
        self.below(chance) == 0
    }
}

/// RAM that records what is used.
struct Recorder<'a> {
    ram: &'a mut [u8; RAM_SIZE],
    reads: Vec<u16>,
    writes: Vec<u16>,
}

impl Memory for Recorder<'_> {
    fn get(&mut self, address: u16) -> u8 {
        self.reads.push(address);
        self.ram[usize::from(address)]
    }
    fn set(&mut self, address: u16, value: u8) {
        self.writes.push(address);
        self.ram[usize::from(address)] = value;
    }
}

/// RAM where blocks end often, and where the directory on page 2 mostly points to blocks. Some seeds
/// have only random bytes.
fn ram(random: &mut Random) -> Ram {
    let mut ram: Ram = vec![0; RAM_SIZE].try_into().unwrap();
    ram.iter_mut().for_each(|byte| *byte = random.byte());
    if !random.one_in(4) {
        for at in (0x1000..0xF000).step_by(9) {
            let end = if random.one_in(6) { 1 + random.below(2) as u8 * 2 } else { 0 };
            ram[at] = random.byte() & 0xFC | end;
        }
        for entry in (0x200..0x600).step_by(2) {
            let block = 0x1000 + random.below(0xE000 / 9) as u16 * 9;
            ram[entry..entry + 2].copy_from_slice(&block.to_le_bytes());
        }
    }
    ram
}

/// Writes one register, as a program could.
fn write(random: &mut Random, dsp: &mut Dsp) {
    let voice = random.below(8) as u8 * 16;
    let (register, value) = match random.below(24) {
        0..=2 => (KON as u8, random.byte() & random.byte()),
        3 => (KOFF as u8, random.byte() & random.byte()),
        4 => (KOFF as u8, 0),
        // FLG: mostly without the reset bit, and with the echo's writes or without.
        5 => (0x6C, random.byte() & if random.one_in(8) { 0xFF } else { 0x3F }),
        6 => (0x6C, random.byte() & 0x1F | if random.one_in(2) { 0x20 } else { 0 }),
        7 => (0x7D, random.byte() & if random.one_in(2) { 0x00 } else { 0x03 }),
        8 => (0x6D, if random.one_in(3) { random.byte() } else { 0xF0 }),
        9 => (0x5D, if random.one_in(4) { random.byte() } else { 2 }),
        10 => (PMON as u8, if random.one_in(2) { 0 } else { random.byte() }),
        11 => (0x3D, random.byte() & random.byte() & random.byte()),
        12 | 13 => (voice | 3, random.byte() >> random.below(8)),
        14 => (voice | 2, if random.one_in(3) { 0 } else { random.byte() }),
        15 => (voice | 4, random.byte() & 0x3F),
        16 | 17 => (voice | 5, random.byte()),
        18 => (voice | 7, random.byte()),
        19 => (voice | random.below(2) as u8, if random.one_in(2) { 0 } else { random.byte() }),
        _ => (random.byte(), random.byte()),
    };
    dsp.write(register, value);
}

/// A chip in the middle of something.
fn busy(random: &mut Random, ram: &mut Ram) -> Dsp {
    let mut dsp = Dsp::new();
    if !random.one_in(8) {
        for register in 0..0x80 {
            dsp.write(register, random.byte());
        }
        for voice in 0..8 {
            let pitch = random.next() as u16 >> random.below(12);
            dsp.write(voice << 4 | 2, pitch as u8);
            dsp.write(voice << 4 | 3, (pitch >> 8) as u8);
            dsp.write(voice << 4 | 4, random.byte() & 0x3F);
        }
        dsp.write(0x5D, 2);
        dsp.write(0x6D, if random.one_in(4) { random.byte() } else { 0xF0 });
        dsp.write(0x7D, random.byte() & 1);
        dsp.write(0x6C, random.byte() & if random.one_in(2) { 0x1F } else { 0x3F });
        dsp.write(KOFF as u8, if random.one_in(2) { 0 } else { random.byte() });
        dsp.write(PMON as u8, if random.one_in(2) { 0 } else { random.byte() });
    }
    dsp.write(KON as u8, random.byte());
    for _ in 0..random.below(32 * 60) {
        dsp.step(ram);
    }
    dsp
}

#[test]
fn many_steps_at_once_are_the_same_as_one_at_a_time() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    for seed in 0..400 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        dsp.set_sound(!random.one_in(3));
        let (mut exact, mut exact_ram) = (dsp.clone(), ram.clone());
        for part in 0..40 {
            let mut register = 0;
            // Sometimes nothing is written for a while, and sometimes a lot is.
            while random.one_in(2) && register < 6 {
                let mut again = Random(random.0);
                write(&mut random, &mut dsp);
                write(&mut again, &mut exact);
                register += 1;
            }
            // Programs change the RAM as well.
            if random.one_in(3) {
                let (address, value) = (random.next() as u16, random.byte());
                ram[usize::from(address)] = value;
                exact_ram[usize::from(address)] = value;
            }
            let steps = match random.below(4) {
                0 => random.below(40),
                1 => random.below(32 * 8),
                2 => random.below(32 * 20),
                _ => random.below(32 * 160),
            };
            let (mut sound, mut exact_sound) = (Vec::new(), Vec::new());
            dsp.run(steps, &mut ram, &mut |left, right| sound.push((left, right)));
            exact_sound.extend((0..steps).filter_map(|_| exact.step(&mut exact_ram)));
            let what = format!("seed {seed}, part {part}, {steps} steps");
            assert_eq!(sound, exact_sound, "{what}");
            assert_eq!(dsp, exact, "{what}");
            assert!(ram == exact_ram, "{what}");
        }
    }
}

#[test]
fn most_samples_of_a_playing_chip_are_made_in_blocks() {
    let mut random = Random(0x0F1E_2D3C_4B5A_6978);
    let (mut blocks, mut exact, mut largest) = (0, 0, 0);
    for _ in 0..200 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        while dsp.next_step() != 0 {
            dsp.step(&mut ram);
        }
        for _ in 0..30 {
            write(&mut random, &mut dsp);
            for _ in 0..4 {
                match dsp.run_block(BLOCK, &mut ram, &mut |_, _| {}) {
                    Ok(samples) => {
                        blocks += samples;
                        largest = largest.max(samples);
                    }
                    Err(samples) => {
                        exact += samples;
                        (0..samples * 32).for_each(|_| _ = dsp.step(&mut ram));
                    }
                }
            }
        }
    }
    println!("{blocks} samples in blocks, and {exact} with exact steps");
    assert!(blocks > exact);
    assert_eq!(largest, BLOCK);
}

/// Checks [`Dsp::access`] for some time, and gives how many pages it said in each set.
fn check_access(dsp: &Dsp, ram: &Ram, samples: u32, what: &str) -> [u32; 2] {
    let access = dsp.access(ram, samples);
    let Access { reads, writes, .. } = access;
    let (mut dsp, mut ram) = (dsp.clone(), ram.clone());
    let mut recorder = Recorder { ram: &mut ram, reads: Vec::new(), writes: Vec::new() };
    for step in 0..samples * 32 {
        dsp.exact_step(&mut recorder);
        for address in recorder.reads.drain(..) {
            assert!(reads.contains(address), "{what}: step {step} reads {address:04X}");
            assert!(access.uses(address), "{what}: step {step} reads byte {address:04X}");
        }
        for address in recorder.writes.drain(..) {
            assert!(writes.contains(address), "{what}: step {step} writes {address:04X}");
            assert!(access.changes(address), "{what}: step {step} writes byte {address:04X}");
        }
    }
    [reads, writes].map(|pages| pages.0.iter().map(|bits| bits.count_ones()).sum())
}

#[test]
fn the_chip_uses_no_ram_that_access_does_not_name() {
    let mut random = Random(0x7777_1234_ABCD_0001);
    let (mut checks, mut all, mut pages) = (0u32, 0u32, 0u32);
    for seed in 0..1500 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        for part in 0..12 {
            for _ in 0..random.below(4) {
                write(&mut random, &mut dsp);
            }
            if random.one_in(3) {
                ram[random.next() as u16 as usize] = random.byte();
            }
            (0..random.below(100)).for_each(|_| _ = dsp.step(&mut ram));
            let samples = [1, 2, 3, 8, 16, 32, 64][random.below(7) as usize];
            let what = format!("seed {seed}, part {part}, {samples} samples");
            let [reads, _] = check_access(&dsp, &ram, samples, &what);
            checks += 1;
            if reads == 256 {
                all += 1;
            } else {
                pages += reads;
            }
        }
    }
    println!(
        "{checks} checks: all pages in {all}, and otherwise {:.1} pages read",
        f64::from(pages) / f64::from(checks - all)
    );
    assert!(all * 4 < checks * 3);
}

#[test]
fn access_stays_true_when_other_pages_are_written() {
    // As the core would use it: the RAM on all other pages changes before the chip
    // catches up, and nothing about the chip may depend on it.
    let mut random = Random(0x5151_0F0F_1234_9999);
    let mut used = 0;
    for seed in 0..600 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        for part in 0..8 {
            write(&mut random, &mut dsp);
            (0..random.below(100)).for_each(|_| _ = dsp.step(&mut ram));
            let samples = 1 + random.below(40);
            let access = dsp.access(&ram, samples);
            if access.reads == Pages::ALL {
                continue;
            }
            used += 1;
            let (mut late, mut late_ram) = (dsp.clone(), ram.clone());
            for address in 0..=0xFFFF {
                if !access.uses(address) {
                    late_ram[usize::from(address)] = random.byte();
                }
            }
            let steps = random.below(samples * 32 + 1);
            let (mut sound, mut late_sound) = (Vec::new(), Vec::new());
            sound.extend((0..steps).filter_map(|_| dsp.step(&mut ram)));
            late.run(steps, &mut late_ram, &mut |left, right| late_sound.push((left, right)));
            let what = format!("seed {seed}, part {part}, {steps} steps");
            assert_eq!(late, dsp, "{what}");
            assert_eq!(late_sound, sound, "{what}");
            for address in (0..=0xFFFF).filter(|&address| access.changes(address)) {
                let at = usize::from(address);
                assert_eq!(late_ram[at], ram[at], "{what}, {address:04X}");
            }
        }
    }
    assert!(used > 500, "only {used} were not all pages");
}

#[test]
fn a_chip_after_power_on_reads_only_the_echo_entry() {
    // Its voices point to address 0, and nothing is read there for them.
    let ram: Ram = vec![0; RAM_SIZE].try_into().unwrap();
    let mut dsp = Dsp::new();
    dsp.write(0x6D, 0x80);
    let mut later = ram.clone();
    (0..64).for_each(|_| _ = dsp.step(&mut later));
    let [reads, writes] = check_access(&dsp, &ram, 64, "power-on");
    let access = dsp.access(&ram, 64);
    assert!(access.reads.contains(0x8000) && !access.reads.contains(0));
    assert_eq!((reads, writes), (1, 0));
    assert_eq!(dsp.access(&ram, 0), Access::default());
}

#[test]
fn without_sound_all_that_a_program_can_see_is_the_same() {
    let mut random = Random(0x2468_ACE0_1357_9BDF);
    for seed in 0..200 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        let (mut silent, mut silent_ram) = (dsp.clone(), ram.clone());
        silent.set_sound(false);
        for part in 0..40 {
            let mut again = Random(random.0);
            write(&mut random, &mut dsp);
            write(&mut again, &mut silent);
            let steps = random.below(32 * 40);
            (0..steps).for_each(|_| _ = dsp.step(&mut ram));
            silent.run(steps, &mut silent_ram, &mut |_, _| panic!("it has sound"));
            let what = format!("seed {seed}, part {part}");
            for register in 0..=0xFF {
                assert_eq!(silent.read(register), dsp.read(register), "{what}, {register:02X}");
            }
            assert!(silent_ram == ram, "{what}");
            // Everything else in the chip too, but for what is only mixed for the output.
            let mut same = dsp.clone();
            same.set_sound(false);
            assert_eq!(same, silent, "{what}");
        }
    }
}

fn save(dsp: &mut Dsp) -> Vec<u8> {
    let mut io = StateIo::save();
    dsp.state(&mut io);
    io.into_bytes()
}

fn load(dsp: &mut Dsp, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    dsp.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}

#[test]
fn a_loaded_chip_goes_on_as_the_one_that_was_saved() {
    let mut random = Random(0x1357_2468_0ACE_0BDF);
    let mut steps_seen = [false; 32];
    for seed in 0..150 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        // It has the state of something else.
        let mut other = busy(&mut random, &mut self::ram(&mut Random(seed + 1)));
        for part in 0..20 {
            write(&mut random, &mut dsp);
            let before = random.below(100);
            dsp.run(before, &mut ram, &mut |_, _| {});
            steps_seen[usize::from(dsp.next_step())] = true;
            let state = save(&mut dsp);
            let mut new = Dsp::new();
            load(&mut new, &state).unwrap();
            load(&mut other, &state).unwrap();
            assert!(new == dsp && other == dsp, "seed {seed}, part {part}");
            assert_eq!(save(&mut new), state);

            // All go on in a RAM of their own, and one of them does many steps at once.
            let (mut rams, mut late_ram) = ([ram.clone(), ram.clone(), ram.clone()], ram.clone());
            let (mut late, mut sound) = (new.clone(), Vec::new());
            let mut plain = dsp.clone();
            for piece in 0..6 {
                let mut again = [Random(random.0), Random(random.0), Random(random.0)];
                write(&mut random, &mut plain);
                write(&mut again[0], &mut new);
                write(&mut again[1], &mut other);
                write(&mut again[2], &mut late);
                let count = random.below(60);
                for _ in 0..count {
                    let made = [&mut plain, &mut new, &mut other]
                        .into_iter()
                        .zip(&mut rams)
                        .map(|(dsp, ram)| dsp.step(ram));
                    let made: Vec<_> = made.collect();
                    assert!(made[0] == made[1] && made[0] == made[2]);
                    assert!(new == plain && other == plain, "seed {seed}, {part}, {piece}");
                    sound.extend(made[0]);
                }
                late.run(count, &mut late_ram, &mut |left, right| {
                    assert_eq!(sound.remove(0), (left, right));
                });
                assert!(late == plain && sound.is_empty(), "seed {seed}, {part}, {piece}");
            }
            assert!(rams.iter().all(|ram| *ram == late_ram));
        }
    }
    assert_eq!(steps_seen, [true; 32]);
}

#[test]
fn whether_the_sound_is_on_is_not_in_a_state() {
    let mut random = Random(0x4444_1234_ABCD_0007);
    for seed in 0..100 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        let state = save(&mut dsp);
        let mut silent = Dsp::new();
        silent.set_sound(false);
        load(&mut silent, &state).unwrap();
        let mut same = dsp.clone();
        same.set_sound(false);
        assert_eq!(silent, same, "seed {seed}");

        // One that had no sound has it where it is loaded, from the next sample on.
        load(&mut dsp, &save(&mut silent)).unwrap();
        let steps = 32 - u32::from(dsp.next_step()) + 32 * 5;
        let mut samples = 0;
        dsp.run(steps, &mut ram, &mut |_, _| samples += 1);
        assert!(samples >= 5, "seed {seed}");
    }
}

#[test]
fn a_damaged_state_is_refused_or_runs() {
    let mut random = Random(0x9999_5678_1234_0003);
    let (mut refused, mut ran) = (0, 0);
    for _ in 0..8 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        dsp.write(0x6C, 0x1F);
        let state = save(&mut dsp);
        for length in 0..state.len() {
            assert!(load(&mut Dsp::new(), &state[..length]).is_err(), "{length}");
        }
        for at in 0..state.len() {
            for value in [0, 1, 0x3F, 0x40, 0x7F, 0x80, 0xFF, random.byte()] {
                let mut damaged = state.clone();
                damaged[at] = value;
                let mut dsp = Dsp::new();
                if load(&mut dsp, &damaged).is_err() {
                    refused += 1;
                    continue;
                }
                ran += 1;
                let samples = 1 + random.below(40);
                dsp.access(&ram, samples);
                (0..40).for_each(|_| _ = dsp.step(&mut ram));
                dsp.access(&ram, samples);
                dsp.run(700, &mut ram, &mut |_, _| {});
            }
        }
    }
    assert!(refused > 1000 && ran > 1000, "{refused} were refused and {ran} ran");
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Dsp::new().state(&mut io);
    assert_eq!(io.shape_hash(), 3932490941141331536, "{}", io.shape());
}

#[test]
fn access_stays_true_when_a_register_that_does_not_decide_it_is_written() {
    let mut random = Random(0x0BAD_CAFE_1357_2468);
    let (mut used, mut written) = (0, 0);
    for seed in 0..1500 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        for part in 0..4 {
            write(&mut random, &mut dsp);
            (0..random.below(100)).for_each(|_| _ = dsp.step(&mut ram));
            let samples = 1 + random.below(64);
            let access = dsp.access(&ram, samples);
            if access.reads == Pages::ALL {
                continue;
            }
            used += 1;
            let mut recorder = Recorder { ram: &mut ram, reads: Vec::new(), writes: Vec::new() };
            for step in 0..samples * 32 {
                let (register, value) = (random.byte() & 0x7F, random.byte());
                if random.one_in(20) && !Dsp::decides_access(register) {
                    dsp.write(register, value);
                    written += 1;
                }
                dsp.exact_step(&mut recorder);
                let what = format!("seed {seed}, part {part}, step {step}");
                for address in recorder.reads.drain(..) {
                    assert!(access.uses(address), "{what} reads {address:04X}");
                }
                for address in recorder.writes.drain(..) {
                    assert!(access.changes(address), "{what} writes {address:04X}");
                }
            }
        }
    }
    assert!(used > 500 && written > 10_000, "only {used} times, with {written} writes");
}

#[test]
fn a_write_that_does_not_matter_changes_nothing_and_only_status_registers_change_by_themselves() {
    let mut random = Random(0x1122_3344_5566_7788);
    let mut same = 0;
    for _ in 0..400 {
        let mut ram = ram(&mut random);
        let mut dsp = busy(&mut random, &mut ram);
        for _ in 0..40 {
            let register = random.byte();
            let value = if random.one_in(4) { random.byte() } else { dsp.read(register) };
            // Being behind does not change the answer.
            let (matters, before) = (dsp.write_matters(register, value), dsp.clone());
            (0..random.below(200)).for_each(|_| _ = dsp.step(&mut ram));
            assert_eq!(dsp.write_matters(register, value), matters, "{register:02X}");
            for register in (0..0x80).filter(|&register| !Dsp::is_status(register)) {
                assert_eq!(dsp.read(register), before.read(register), "{register:02X}");
            }
            let before = dsp.clone();
            dsp.write(register, value);
            if !matters {
                assert_eq!(dsp, before, "{register:02X}");
                same += 1;
            }
        }
    }
    assert!(same > 1000, "only {same} did not matter");
}
