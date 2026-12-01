//! Copies, savestates, and running without a picture. `same.rs` has savestates at random moments.

mod common;

use common::{Bench, Random, Shown, load, rgb, save};
use forge_state::{StateIo, Stateful};
use snes_ppu::{Beam, Ppu, Region};

/// A picture of mode 1 with a scrolled layer, math and an object.
fn scene() -> Bench {
    let mut bench = Bench::new();
    bench.tile(0x1000 + 16, 4, |x, y| (x * 2 + y) as u8 & 15);
    bench.vram(0, &[1; 1024]);
    bench.set(0x05, 1);
    bench.set(0x0B, 1);
    bench.set(0x2C, 0x11);
    bench.set(0x31, 0x21);
    bench.set(0x32, 0xE5);
    bench.object(3, [100, 50, 1, 0x30], 0);
    bench
}

/// Goes on from the middle of a line.
fn go_on(ppu: &mut Ppu) -> Shown {
    ppu.write(0x32, 0x9F, Beam::new(100, 620));
    ppu.write(0x0D, 0x35, Beam::new(100, 700));
    ppu.write(0x0D, 0x00, Beam::new(100, 706));
    ppu.write(0x33, 0x08, Beam::new(140, 500));
    ppu.catch_up(Beam::new(225, 0));
    Shown::of(ppu)
}

#[test]
fn a_copy_in_the_middle_of_a_line_changes_nothing_that_follows() {
    let mut bench = scene();
    bench.set(0x00, 0x0F);
    let mut plain = bench.ppu.clone();
    let expected = go_on(&mut plain);

    for clock in [0, 87, 88, 89, 301, 600] {
        let mut original = bench.ppu.clone();
        original.catch_up(Beam::new(100, clock));
        let mut copy = original.clone();
        assert!(copy == original);
        assert_eq!(go_on(&mut original), expected);
        assert_eq!(go_on(&mut copy), expected);
        assert!(copy == plain && original == plain);
    }
}

#[test]
fn loading_a_state_uses_the_memory_that_is_there() {
    let mut bench = scene();
    bench.set(0x00, 0x0F);
    bench.ppu.catch_up(Beam::new(100, 400));

    let mut other = Ppu::new(Region::Pal);
    other.catch_up(Beam::new(30, 0));
    let places = |ppu: &Ppu| (ppu.vram().as_ptr(), ppu.picture().pixels.as_ptr());
    let before = places(&other);
    other.load(&bench.ppu);
    assert_eq!(places(&other), before);
    assert!(other == bench.ppu);
    assert_eq!(go_on(&mut other), go_on(&mut bench.ppu));
}

#[test]
fn without_a_picture_the_last_one_stays() {
    let mut bench = scene();
    let first = bench.show();
    bench.ppu.set_picture(false);
    bench.ppu.start_frame();
    bench.ppu.write(0x21, 0, Beam::new(0, 100));
    bench.ppu.write(0x22, 0xFF, Beam::new(0, 100));
    bench.ppu.write(0x22, 0x7F, Beam::new(0, 100));
    assert_eq!(bench.finish(), first);

    bench.ppu.set_picture(true);
    bench.ppu.start_frame();
    let second = bench.finish();
    assert_eq!(second.at(8 * 20, 0), first.at(8 * 20, 0));
    assert_ne!(second, first);
    assert_eq!(bench.ppu.cgram()[0], rgb(31, 31, 31));
}

/// A PPU in the middle of other things, with a picture that has all of its rows and high
/// resolution.
fn other() -> Ppu {
    let mut bench = scene();
    bench.set(0x33, 0x0D);
    bench.set(0x21, 0);
    bench.set_word(0x22, rgb(1, 2, 3));
    bench.show();
    bench.ppu.start_frame();
    bench.ppu.catch_up(Beam::new(77, 777));
    bench.ppu
}

#[test]
fn a_saved_state_goes_on_in_another_ppu_from_the_middle_of_any_line() {
    let mut bench = scene();
    bench.set(0x00, 0x0F);
    let mut plain = bench.ppu.clone();
    let expected = go_on(&mut plain);

    let mut random = Random(0x1234_5678_9ABC_DEF1);
    let clocks = [0, 87, 88, 89, 93, 301, 600, 619];
    let moments = clocks.map(|clock| Beam::new(100, clock));
    let others = (0..40).map(|_| Beam::new(random.below(100) as u16, random.below(1364) as u16));
    for at in moments.into_iter().chain(others) {
        let mut original = bench.ppu.clone();
        original.catch_up(at);
        let state = save(&mut original);
        for mut loaded in [Ppu::new(Region::Ntsc), other()] {
            load(&mut loaded, &state).unwrap();
            assert_eq!(loaded.hardware(), original.hardware());
            assert!(save(&mut loaded) == state, "{at:?}");
            let mut saved = original.clone();
            assert_eq!(go_on(&mut saved), expected);
            assert_eq!(go_on(&mut loaded), expected, "{at:?}");
            assert_eq!(loaded.hardware(), plain.hardware());
        }
    }
}

#[test]
fn after_a_frame_a_state_has_no_picture_unless_it_is_interlaced() {
    let mut bench = scene();
    bench.show();
    let mut state = save(&mut bench.ppu);
    assert!(state.len() < 0x1_0000 + 2000, "{}", state.len());
    let mut loaded = other();
    load(&mut loaded, &state).unwrap();
    let picture = loaded.picture();
    assert_eq!((picture.width, picture.height, picture.interlaced), (256, 224, false));
    assert!(picture.pixels.iter().all(|&pixel| pixel == 0));

    // The next pictures are the same, also when they are interlaced, where it is in the state.
    for setini in [0x00, 0x01, 0x01, 0x01, 0x09, 0x05, 0x05, 0x01, 0x00] {
        for ppu in [&mut bench.ppu, &mut loaded] {
            ppu.start_frame();
            ppu.write(0x33, setini, Beam::new(0, 100));
            ppu.write(0x0D, setini + 3, Beam::new(0, 100));
            ppu.catch_up(Beam::new(ppu.vblank_line(), 0));
        }
        let shown = Shown::of(&bench.ppu);
        assert_eq!(Shown::of(&loaded), shown);
        state = save(&mut bench.ppu);
        assert!(save(&mut loaded) == state);
        assert_eq!(state.len() > 0x2_0000, setini & 1 != 0);
        loaded = other();
        load(&mut loaded, &state).unwrap();
        assert!(setini & 1 == 0 || Shown::of(&loaded) == shown);
    }
}

#[test]
fn whether_there_are_pictures_is_not_in_a_state() {
    let mut bench = scene();
    bench.show();
    let mut headless = bench.ppu.clone();
    headless.set_picture(false);
    for ppu in [&mut bench.ppu, &mut headless] {
        ppu.start_frame();
        ppu.catch_up(Beam::new(0, 500));
    }
    let before = save(&mut headless);
    assert!(save(&mut bench.ppu) == before);

    // Before its first line, the one that loads it decides.
    let mut loaded = Ppu::new(Region::Ntsc);
    load(&mut loaded, &before).unwrap();
    loaded.catch_up(Beam::new(225, 0));
    assert_eq!(Shown::of(&loaded), bench.finish());
    assert_eq!(loaded.hardware(), bench.ppu.hardware());
    let mut loaded = Ppu::new(Region::Ntsc);
    loaded.set_picture(false);
    load(&mut loaded, &before).unwrap();
    loaded.catch_up(Beam::new(100, 0));
    let without = save(&mut loaded);
    assert!(without.len() < 0x1_0000 + 2000);

    // In the middle of a picture, what was left out cannot be drawn.
    let mut later = Ppu::new(Region::Ntsc);
    load(&mut later, &without).unwrap();
    later.catch_up(Beam::new(225, 0));
    assert!(later.picture().pixels.iter().all(|&pixel| pixel == 0));
    assert_eq!(later.hardware(), bench.ppu.hardware());
    later.start_frame();
    assert_eq!(Bench { ppu: later }.finish(), Shown::of(&bench.ppu));
}

/// Goes on for more than a frame, with all that the state can decide.
fn run(ppu: &mut Ppu, from: Beam) {
    let mut line = from.line;
    for frame in 0..2 {
        while line < ppu.frame_lines() {
            let at = Beam::new(line, from.clock);
            for reg in [0x34, 0x37, 0x38, 0x39, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F] {
                ppu.read(reg, at, 0);
            }
            for (reg, value) in [(0x04, 0x55), (0x18, 0x55), (0x22, 0x55), (0x0D, line as u8)] {
                ppu.write(reg, value, at);
            }
            line += 31;
        }
        ppu.catch_up(Beam::new(ppu.vblank_line().max(line), 0));
        ppu.picture();
        ppu.start_frame();
        ppu.write(0x05, frame * 7, Beam::new(0, 0));
        line = 0;
    }
}

#[test]
fn a_damaged_state_is_refused_or_runs() {
    let mut random = Random(0x0F0F_1234_5555_AAA1);
    let (mut refused, mut ran) = (0, 0);
    for (at, setini) in [(Beam::new(0, 700), 0), (Beam::new(3, 600), 9), (Beam::new(230, 50), 1)] {
        let mut bench = scene();
        bench.set(0x33, setini);
        bench.set(0x00, 0x0F);
        bench.ppu.catch_up(at);
        let state = save(&mut bench.ppu);
        // VRAM can have any values, and is at the start of what is most of a state.
        let vram = 250..0x1_0000;
        let places = (0..state.len()).filter(|at| !vram.contains(at) || at % 4099 == 0);
        // Of the pixels too, only some.
        let places = places.filter(|&at| at < 0x1_0000 + 3000 || at % 2099 == 0);
        // It is also loaded after one that was refused.
        let mut ppu = Ppu::new(Region::Ntsc);
        let mut damaged = state.clone();
        for place in places.collect::<Vec<_>>() {
            if random.once_in(8) {
                assert!(load(&mut ppu, &state[..place]).is_err(), "{place}");
            }
            for value in [0xFF, random.byte()] {
                damaged[place] = value;
                let result = load(&mut ppu, &damaged);
                damaged[place] = state[place];
                if result.is_err() {
                    refused += 1;
                    continue;
                }
                ran += 1;
                // Where it is cannot be known, so it goes on from the first line that can be.
                let line = save_line(&mut ppu);
                ppu.set_exact(random.once_in(20));
                if random.once_in(8) {
                    run(&mut ppu, Beam::new(line, at.clock));
                }
            }
        }
    }
    assert!(refused > 500 && ran > 1000, "{refused} were refused and {ran} ran");
}

/// The line that a PPU has caught up to, which is the first part of its section.
fn save_line(ppu: &mut Ppu) -> u16 {
    let state = save(ppu);
    u16::from_le_bytes([state[16], state[17]])
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    let mut ppu = scene().ppu;
    ppu.catch_up(Beam::new(10, 500));
    ppu.state(&mut io);
    assert_eq!(io.shape_hash(), 127550115698444816);
}
