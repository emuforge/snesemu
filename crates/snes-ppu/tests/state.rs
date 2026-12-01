//! Copies, loaded states, and running without a picture.

mod common;

use common::{Bench, Shown, rgb};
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
