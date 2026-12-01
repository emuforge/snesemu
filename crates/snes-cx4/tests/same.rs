//! Running in any pieces is the same as step by step, loaded states go on as what was saved, and the
//! time of the next event is never too late, with random programs, states and accesses.

mod common;

use common::{BASE, Random, Rig};
use forge_state::{StateIo, Stateful};
use snes_cx4::{Cx4, Rate, Work};

/// A random instruction: half of the time any, and else one that does more to the cache, the
/// cartridge and the time.
fn instruction(random: &mut Random) -> u16 {
    let low = random.below(256) as u16;
    let any = random.next() as u16;
    match random.below(20) {
        0 => 0x612E,
        1 => 0x612F,
        2 => 0xE12F,
        3 => 0x1C00,
        4 => 0x4000,
        5 => 0x0A00 | low,
        6 => 0x2A00 | low,
        7 => 0x3C00,
        8 => 0x7C00 | low & 3,
        9 => 0x7D00,
        10 => 0x2400 | any & 0x0301,
        _ => any,
    }
}

/// Where programs, DMA and the cartridge's accesses can be: often where there is something.
fn address(random: &mut Random) -> u32 {
    let low = random.below(0x2000) as u32;
    match random.below(6) {
        0 | 1 => BASE | low,
        2 | 3 => 0x70_0000 | low,
        4 => 0x6000 | low,
        _ => random.below(1 << 24) as u32,
    }
}

/// A chip with random programs in its ROM, which has a random size.
fn random_rig(random: &mut Random) -> Rig {
    let mut rig = Rig::new();
    let size = [0x8000, 0x1_0000, 0x1_8000, 0x1234, 1, 0][random.below(6) as usize];
    rig.rom.truncate(size);
    for bytes in rig.rom.as_chunks_mut().0 {
        *bytes = instruction(random).to_le_bytes();
    }
    rig.ram.truncate([0x2000, 0x800, 100, 0][random.below(4) as usize]);
    rig.ram.fill_with(|| random.next() as u8);
    rig.chip.cpu.mar = address(random);
    rig.chip.cpu.p = random.below(4) as u16;
    rig.write(0x7F50, random.next() as u8);
    rig.write(0x7F51, random.below(2) as u8);
    rig
}

/// One access by the main processor, which is the same for all chips that get it.
#[derive(Clone, Copy, Debug)]
struct Use {
    wait: u64,
    address: u32,
    write: Option<u8>,
}

/// What the main processor does: a few accesses, or one that starts something, with all that it
/// needs before it.
fn uses(random: &mut Random) -> Vec<Use> {
    let now = |address, value| Use { wait: 0, address, write: Some(value) };
    let waits = [3, 40, 700, 9000];
    let longest = waits[random.below(4) as usize];
    let wait = random.below(longest);
    let mut all = Vec::new();
    match random.below(12) {
        0 | 1 => {
            let (from, to) = (address(random), address(random));
            let length = random.below(300) as u16;
            let values = [from as u8, (from >> 8) as u8, (from >> 16) as u8, length as u8];
            all.extend((0x7F40..).zip(values).map(|(at, value)| now(at, value)));
            all.extend([now(0x7F44, (length >> 8) as u8), now(0x7F45, to as u8)]);
            all.extend([now(0x7F46, (to >> 8) as u8), now(0x7F47, (to >> 16) as u8)]);
        }
        2 => all.extend([now(0x7F4D, random.below(4) as u8), now(0x7F48, random.next() as u8)]),
        3..=5 => {
            all.extend([now(0x7F4D, random.below(4) as u8), now(0x7F4E, 0)]);
            all.push(now(0x7F4F, random.next() as u8));
        }
        6 => all.push(now(0x7F4C, random.below(4) as u8)),
        7 => all.push(now(0x7F51, random.below(2) as u8)),
        8 => all.push(now(0x7F55 + random.below(9) as u32, 0)),
        9 => {
            let address = [0x7F53, 0x7F5D, 0x7F5E, 0x7F50][random.below(4) as usize];
            all.push(now(address, random.next() as u8));
        }
        10 => all.push(now(address(random), random.next() as u8)),
        _ => {
            let near = 0x7F40 + random.below(0xC0) as u32;
            let address = if random.below(2) == 0 { near } else { address(random) };
            all.push(Use { wait: 0, address, write: None });
        }
    }
    all[0].wait = wait;
    all
}

impl Use {
    fn apply(self, rig: &mut Rig) -> Option<u8> {
        match self.write {
            Some(value) => {
                rig.write(self.address, value);
                None
            }
            None => rig.read(self.address),
        }
    }
}

#[test]
fn any_pieces_give_the_same_as_step_by_step_with_accesses_between() {
    let mut random = Random(0x1234_5678);
    let mut worked = 0;
    for round in 0..400 {
        // `late` runs only when it is used, `pieces` in random pieces, and `steps` at each clock.
        let mut late = random_rig(&mut random);
        let (mut pieces, mut steps) = (late.clone(), late.clone());
        for _ in 0..40 {
            for used in uses(&mut random) {
                late.clock += used.wait;
                while pieces.clock < late.clock {
                    let piece = random.below(60).min(late.clock - pieces.clock);
                    pieces.wait(piece);
                }
                while steps.clock < late.clock {
                    steps.wait(1);
                }
                let read = used.apply(&mut late);
                assert_eq!(read, used.apply(&mut pieces), "{round}: {used:X?}");
                assert_eq!(read, used.apply(&mut steps), "{round}: {used:X?}");
                assert!(late == pieces, "{round}: {used:X?}, in pieces");
                assert!(late == steps, "{round}: {used:X?}, by each clock");
                worked += u32::from(late.chip.work != Work::Idle);
            }
        }
    }
    assert!(worked > 10_000, "the chip was at work after only {worked} accesses");
}

#[test]
fn a_copy_at_any_time_goes_on_in_the_same_way() {
    let mut random = Random(0x9876_5432);
    for _ in 0..300 {
        let mut rig = random_rig(&mut random);
        for used in (0..20).flat_map(|_| uses(&mut random)).collect::<Vec<_>>() {
            rig.wait(used.wait);
            let mut copy = rig.clone();
            let length = random.below(2000);
            copy.wait(length);
            let mut whole = rig.clone();
            whole.wait(length);
            assert!(copy == whole);
            used.apply(&mut rig);
        }
    }
}

#[test]
fn the_next_event_is_never_late_and_exact_for_a_load() {
    let mut random = Random(0xABCD_EF01);
    let (mut events, mut seen) = (0, 0);
    for round in 0..600 {
        let mut rig = random_rig(&mut random);
        rig.write(0x7F51, 0);
        for _ in 0..12 {
            for used in uses(&mut random) {
                rig.wait(used.wait);
                used.apply(&mut rig);
            }
            if rig.chip.irq() {
                rig.write(0x7F51, 1);
                rig.write(0x7F51, 0);
            }
            // From here, nobody touches the chip.
            let mut other = rig.clone();
            let end = other.clock + 6000;
            let mut next = other.chip.next_event();
            events += u32::from(next.is_some());
            while other.clock < end {
                other.wait(1);
                if other.chip.irq() {
                    seen += 1;
                    assert!(next.is_some_and(|next| next <= other.clock), "{round}: {next:?}");
                    break;
                }
                // It can be asked again when its time has come, and only then.
                if next == Some(other.clock) {
                    next = other.chip.next_event();
                }
            }
        }
    }
    assert!(events > 300 && seen > 300, "{events} events and {seen} interrupts");

    let mut rig = Rig::new();
    rig.write(0x7F51, 0);
    rig.write(0x7F48, 0);
    for _ in 0..3 {
        let next = rig.chip.next_event().unwrap();
        let mut other = rig.clone();
        other.wait(next - 1 - other.clock);
        assert!(!other.chip.irq());
        other.wait(1);
        assert!(other.chip.irq());
        rig.wait(123);
        rig.write(0x7F57, 0);
    }
}

#[test]
fn random_programs_never_panic_and_work_always_ends_with_7f53() {
    let mut random = Random(0x5555_AAAA);
    let mut ran = 0;
    for _ in 0..3000 {
        let mut rig = random_rig(&mut random);
        rig.set_long(0x7F49, address(&mut random));
        rig.start(random.next() as u16, random.next() as u8);
        let start = rig.chip.now;
        rig.wait(20_000);
        ran += rig.chip.now - start;
        // It never did more than its time.
        assert!(rig.chip.now < rig.chip.rate.cycle(rig.clock) + 16 || rig.chip.is_quiet());
        rig.write(0x7F53, 0);
        assert!(rig.chip.is_quiet() && rig.chip.next_event().is_none());
    }
    assert!(ran > 1_000_000, "{ran}");
}

#[test]
fn a_quiet_chip_does_nothing_for_any_time() {
    let mut rig = Rig::new();
    rig.load(0, 0);
    let before = rig.chip.clone();
    rig.wait(1 << 50);
    assert_eq!(rig.chip, before);
}

fn save(chip: &mut Cx4) -> Vec<u8> {
    let mut io = StateIo::save();
    chip.state(&mut io);
    io.into_bytes()
}

fn load(chip: &mut Cx4, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    chip.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}

/// A number for each kind of work, and more for an access and being suspended.
fn kind(chip: &Cx4) -> usize {
    let work = match chip.work {
        Work::Idle => 0,
        Work::Run => 1,
        Work::Load { .. } => 2,
        Work::Dma { .. } => 3,
        Work::Stuck => 4,
    };
    work + 5 * usize::from(chip.suspension.is_some()) + 10 * usize::from(chip.access.is_some())
}

#[test]
fn a_loaded_chip_fits_its_time_and_goes_on_as_the_one_that_was_saved() {
    let mut random = Random(0x1111_2222_3333);
    let mut seen = [0; 20];
    for round in 0..300 {
        let mut rig = random_rig(&mut random);
        rig.chip.rate = if round % 2 == 0 { Rate::NTSC } else { Rate::PAL };
        // It has the state of something else.
        let mut other = random_rig(&mut random);
        (0..5).flat_map(|_| uses(&mut random)).collect::<Vec<_>>().iter().for_each(|used| {
            used.apply(&mut other);
        });
        for _ in 0..30 {
            for used in uses(&mut random) {
                rig.wait(used.wait);
                used.apply(&mut rig);
            }
            // Some are saved in the middle of what that started, and some at once.
            let wait = random.below(400) * random.below(2);
            rig.wait(wait);
            seen[kind(&rig.chip)] += 1;
            let state = save(&mut rig.chip);
            let mut new = Cx4::new(rig.chip.rate);
            let mut old = other.chip.clone();
            old.rate = rig.chip.rate;
            let mut plain = rig.clone();
            let mut rigs = [&mut new, &mut old].map(|chip| {
                load(chip, &state).unwrap();
                assert!(chip.fits(rig.clock), "{round}: {chip:?} at {}", rig.clock);
                Rig { chip: chip.clone(), ..rig.clone() }
            });
            for used in uses(&mut random) {
                for rig in rigs.iter_mut().chain([&mut plain]) {
                    rig.wait(used.wait / 8);
                }
                let read = used.apply(&mut plain);
                for rig in &mut rigs {
                    assert_eq!(used.apply(rig), read);
                    assert!(*rig == plain, "{round}: {used:X?}");
                }
            }
            other = rigs[1].clone();
        }
    }
    // All of them, where most accesses are while the program runs.
    assert!((0..10).chain([11, 16]).all(|kind| seen[kind] > 5), "{seen:?}");
}

#[test]
fn a_damaged_state_is_refused_or_runs_soon() {
    let mut random = Random(0x7777_1234_0005);
    let (mut refused, mut not_now, mut ran) = (0, 0, 0);
    for _ in 0..24 {
        let mut rig = random_rig(&mut random);
        rig.clock = 50_000_000;
        rig.wait(0);
        for used in (0..3).flat_map(|_| uses(&mut random)).collect::<Vec<_>>() {
            rig.wait(used.wait % 500);
            used.apply(&mut rig);
        }
        let state = save(&mut rig.chip);
        let mut other = rig.clone();
        // The RAM and the cache can have any values.
        let places = (0..state.len()).filter(|&at| !(250..0xFF0).contains(&at) || at % 97 == 0);
        for at in places {
            assert!(load(&mut other.chip, &state[..at]).is_err(), "{at}");
            for value in [0, 1, 4, 0x7F, 0x80, 0xFF, random.next() as u8] {
                let mut damaged = state.clone();
                damaged[at] = value;
                if load(&mut other.chip, &damaged).is_err() {
                    refused += 1;
                } else if !other.chip.fits(rig.clock) {
                    not_now += 1;
                } else {
                    ran += 1;
                    other.clock = rig.clock;
                    let (before, late) = (other.chip.now, other.chip.rate.cycle(rig.clock));
                    assert!(
                        before >= late || !matches!(other.chip.work, Work::Run) || {
                            let suspension = other.chip.suspension.unwrap();
                            before >= suspension.since
                        }
                    );
                    let _ = other.chip.next_event();
                    other.wait(3000);
                    other.write(0x7F5D, 0);
                    other.wait(3000);
                    let _ = other.chip.next_event();
                }
            }
        }
    }
    assert!(refused > 1000 && not_now > 100 && ran > 1000, "{refused}, {not_now} and {ran}");
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Cx4::new(Rate::NTSC).state(&mut io);
    let first = io.shape_hash();
    let mut io = StateIo::probe();
    let mut rig = Rig::new();
    rig.write(0x7F48, 0);
    rig.write(0x7F55, 0);
    rig.chip.state(&mut io);
    assert_eq!(io.shape_hash(), first, "what the chip does makes no difference");
    assert_eq!(first, 11754233084272306148);
}
