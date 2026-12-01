//! Windows, colour math, black areas and brightness.

mod common;

use common::{Bench, Shown, rgb};

const MAIN: u16 = rgb(20, 10, 31);
const SUB: u16 = rgb(16, 5, 1);
const FIXED: u16 = rgb(3, 12, 8);
const BACKDROP: u16 = rgb(7, 9, 11);

/// Mode 1 with BG1 on the main screen (`MAIN`) and BG2 on the sub screen (`SUB`). Both
/// have pixels only in the left half of each tile.
fn two_layers() -> Bench {
    let mut bench = Bench::new();
    bench.tile(0x4000, 4, |x, _| u8::from(x < 4));
    bench.vram(0, &[0; 1024]);
    bench.vram(0x400, &[1 << 10; 1024]);
    bench.set(0x08, 0x04);
    bench.set(0x0B, 0x44);
    bench.set(0x05, 1);
    bench.set(0x2C, 1);
    bench.set(0x2D, 2);
    bench.colour(0, BACKDROP);
    bench.colour(1, MAIN);
    bench.colour(17, SUB);
    for (channel, shift) in [(0x20, 0), (0x40, 5), (0x80, 10)] {
        bench.set(0x32, channel | (FIXED >> shift & 31) as u8);
    }
    bench
}

/// The colours where BG1 and BG2 are, and where neither is.
fn both(shown: &Shown) -> [u16; 2] {
    [shown.at(80, 100), shown.at(84, 100)]
}

/// What is done with two channels. The result is limited to 0 to 31 after it.
type Channels = fn(i32, i32) -> i32;

/// Does something with each channel.
fn each(a: u16, b: u16, math: Channels) -> u16 {
    [0, 5, 10]
        .map(|shift| {
            let channel = math(i32::from(a >> shift & 31), i32::from(b >> shift & 31));
            (channel.clamp(0, 31) as u16) << shift
        })
        .iter()
        .sum()
}

#[test]
fn math_uses_the_fixed_colour_or_the_sub_screen() {
    let kinds: [(u8, Channels); 4] = [
        (0x00, |a, b| a + b),
        (0x40, |a, b| (a + b) / 2),
        (0x80, |a, b| a - b),
        (0xC0, |a, b| (a - b).max(0) / 2),
    ];
    for (kind, math) in kinds {
        let mut bench = two_layers();
        bench.set(0x31, 0x21 | kind);
        let expected = [each(MAIN, FIXED, math), each(BACKDROP, FIXED, math)];
        assert_eq!(both(&bench.show()), expected, "fixed colour, ${kind:02X}");

        // Where the sub screen has nothing, the fixed colour is used without halving.
        let mut bench = two_layers();
        bench.set(0x30, 0x02);
        bench.set(0x31, 0x21 | kind);
        let whole = kinds[usize::from(kind >> 7) * 2].1;
        let expected = [each(MAIN, SUB, math), each(BACKDROP, FIXED, whole)];
        assert_eq!(both(&bench.show()), expected, "sub screen, ${kind:02X}");
    }
}

#[test]
fn only_layers_that_are_chosen_have_math() {
    for (layers, expected) in [
        (0x00, [MAIN, BACKDROP]),
        (0x01, [each(MAIN, FIXED, |a, b| a + b), BACKDROP]),
        (0x20, [MAIN, each(BACKDROP, FIXED, |a, b| a + b)]),
        // BG2 is not in front on the main screen.
        (0x1E, [MAIN, BACKDROP]),
    ] {
        let mut bench = two_layers();
        bench.set(0x31, layers);
        assert_eq!(both(&bench.show()), expected, "${layers:02X}");
    }
}

#[test]
fn objects_have_math_only_with_palettes_4_to_7() {
    for palette in 0..8 {
        let mut bench = Bench::new();
        bench.tile(0x4000, 4, |_, _| 1);
        bench.set(0x01, 0x02);
        bench.object(0, [80, 99, 0, palette << 1], 0);
        bench.set(0x2C, 0x10);
        bench.set(0x31, 0x10);
        bench.set(0x32, 0x9F);
        let entry = 128 + u16::from(palette) * 16 + 1;
        let expected = if palette < 4 { entry } else { entry | 31 << 10 };
        assert_eq!(bench.show().at(80, 100), expected, "palette {palette}");
    }
}

#[test]
fn areas_without_math_and_black_areas_follow_the_colour_window() {
    let sum = each(MAIN, FIXED, |a, b| a + b);
    // The window has the x from 64 to 127. Inside is 80, and outside is 160.
    for area in 0..4u8 {
        let applies = [area & 2 != 0, area & 1 != 0];
        for (shift, changed) in [(4, MAIN), (6, FIXED)] {
            let mut bench = two_layers();
            bench.set(0x25, 0x20);
            bench.set(0x26, 64);
            bench.set(0x27, 127);
            bench.set(0x30, area << shift);
            bench.set(0x31, 0x01);
            let shown = bench.show();
            let expected = applies.map(|applies| if applies { changed } else { sum });
            let found = [shown.at(80, 100), shown.at(160, 100)];
            assert_eq!(found, expected, "area {area}, bits from {shift}");
        }
    }
}

#[test]
fn black_areas_are_not_halved() {
    let mut bench = two_layers();
    bench.set(0x30, 0xC0);
    bench.set(0x31, 0x41);
    // The backdrop has no math, and is just black.
    assert_eq!(both(&bench.show()), [FIXED, 0]);
    let mut bench = two_layers();
    bench.set(0x30, 0xC2);
    bench.set(0x31, 0x41);
    assert_eq!(both(&bench.show()), [SUB, 0]);
}

#[test]
fn high_resolution_math_treats_a_sub_pixel_like_the_main_pixel_before_it() {
    let mut bench = two_layers();
    bench.set(0x30, 0x02);
    bench.set(0x31, 0xC1);
    bench.set(0x33, 0x08);
    let shown = bench.show();
    let half: Channels = |a, b| (a - b).max(0) / 2;
    // Nothing is before the first one.
    assert_eq!(shown.at(0, 100), SUB);
    assert_eq!(shown.at(1, 100), each(MAIN, SUB, half));
    assert_eq!(shown.at(2, 100), each(SUB, MAIN, half));
    // At x = 4, both layers are empty. The sub pixel there comes after a main pixel with
    // math, and has the colour of the main backdrop. The next has none before it.
    assert_eq!(shown.at(7, 100), each(MAIN, SUB, half));
    assert_eq!(shown.at(8, 100), each(BACKDROP, MAIN, half));
    assert_eq!(shown.at(9, 100), BACKDROP);
    assert_eq!(shown.at(10, 100), BACKDROP);
    assert_eq!(shown.at(16, 100), SUB, "the main pixel before it is the backdrop");
}

#[test]
fn black_areas_reach_the_sub_pixel_after_them() {
    let mut bench = two_layers();
    bench.set(0x25, 0x20);
    bench.set(0x26, 1);
    bench.set(0x27, 1);
    bench.set(0x30, 0x80);
    bench.set(0x33, 0x08);
    let row = bench.show().rows[100][..8].to_vec();
    assert_eq!(row, [SUB, MAIN, SUB, 0, 0, MAIN, SUB, MAIN]);
}

#[test]
fn brightness_comes_after_math() {
    for (level, sixteenths) in [(0, 0), (1, 2), (7, 8), (14, 15), (15, 16)] {
        let mut bench = two_layers();
        bench.set(0x31, 0x01);
        bench.set(0x00, level);
        let scale = |colour: u16| {
            let channel = |shift: u32| ((colour >> shift & 31) * sixteenths / 16) << shift;
            channel(0) | channel(5) | channel(10)
        };
        let expected = [scale(each(MAIN, FIXED, |a, b| a + b)), scale(BACKDROP)];
        assert_eq!(both(&bench.finish()), expected, "brightness {level}");
    }
}

/// Where BG1 is hidden, with windows 1 (40 to 100) and 2 (80 to 160).
fn hidden(select: u8, logic: u8, x: usize) -> bool {
    let mut bench = Bench::new();
    bench.tile(0x4000, 4, |_, _| 1);
    bench.vram(0, &[0; 1024]);
    bench.set(0x0B, 0x04);
    bench.set(0x05, 1);
    bench.set(0x2C, 1);
    bench.set(0x2E, 1);
    bench.set(0x23, select);
    bench.set(0x2A, logic);
    for (reg, edge) in (0x26..).zip([40, 100, 80, 160]) {
        bench.set(reg, edge);
    }
    bench.show().at(x, 100) == 0
}

#[test]
fn windows_are_inverted_and_combined_as_chosen() {
    for x in [0, 39, 40, 79, 80, 100, 101, 160, 161, 255] {
        let one = (40..=100).contains(&x);
        let two = (80..=160).contains(&x);
        for (select, expected) in [
            (0b0000, false),
            (0b0101, false),
            (0b0010, one),
            (0b0011, !one),
            (0b1000, two),
            (0b1100, !two),
        ] {
            // With one window or none, the logic does not matter.
            for logic in 0..4 {
                assert_eq!(hidden(select, logic, x), expected, "{select:04b}, {logic}, {x}");
            }
        }
        for (select, one, two) in [(0b1010, one, two), (0b1111, !one, !two), (0b1011, !one, two)] {
            let results = [one | two, one & two, one ^ two, !(one ^ two)];
            for (logic, expected) in (0..).zip(results) {
                assert_eq!(hidden(select, logic, x), expected, "{select:04b}, {logic}, {x}");
            }
        }
    }
}

#[test]
fn a_window_with_its_left_after_its_right_is_nowhere() {
    let mut bench = two_layers();
    bench.set(0x2E, 1);
    bench.set(0x26, 101);
    bench.set(0x27, 100);
    bench.set(0x23, 0x02);
    assert_eq!(both(&bench.show()), [MAIN, BACKDROP]);
    let mut bench = two_layers();
    bench.set(0x2E, 1);
    bench.set(0x26, 101);
    bench.set(0x27, 100);
    bench.set(0x23, 0x03);
    assert_eq!(both(&bench.show()), [BACKDROP, BACKDROP]);
}

#[test]
fn each_screen_chooses_whether_windows_hide_its_layers() {
    let sum = each(MAIN, MAIN, |a, b| a + b);
    for (tmw, tsw, expected) in [
        (0, 0, sum),
        (1, 0, each(BACKDROP, MAIN, |a, b| a + b)),
        (0, 1, each(MAIN, FIXED, |a, b| a + b)),
    ] {
        let mut bench = two_layers();
        bench.set(0x2D, 1);
        bench.set(0x30, 0x02);
        bench.set(0x31, 0x21);
        bench.set(0x23, 0x02);
        bench.set(0x27, 255);
        bench.set(0x2E, tmw);
        bench.set(0x2F, tsw);
        assert_eq!(both(&bench.show())[0], expected, "TMW {tmw}, TSW {tsw}");
    }
}

#[test]
fn every_layer_has_its_own_window() {
    // The register and the shift of each target's four bits, and of its logic.
    for (layer, (select, shift)) in
        [(0x23, 0), (0x23, 4), (0x24, 0), (0x24, 4), (0x25, 0)].into_iter().enumerate()
    {
        let shown = |select_bits: u8| {
            let mut bench = Bench::new();
            bench.tile(0x4000, 4, |_, _| 1);
            bench.vram(0, &[0; 1024]);
            bench.set(0x0B, 0x44);
            bench.set(0x0C, 0x44);
            bench.set(0x01, 0x02);
            bench.object(0, [80, 99, 0, 0], 0);
            bench.set(0x2C, 1 << layer);
            bench.set(0x2E, 0x1F);
            bench.set(0x27, 255);
            bench.set(select, select_bits);
            bench.show().at(80, 100)
        };
        assert_ne!(shown(!(0x0F << shift)), 0, "layer {layer}: the others' windows");
        assert_eq!(shown(0x02 << shift), 0, "layer {layer}");
    }
}
