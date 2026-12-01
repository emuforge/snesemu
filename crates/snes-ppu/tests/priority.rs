//! What is in front of what, in each mode.

mod common;

use common::Bench;

/// BGMODE, SETINI, and the documented order from front to back (SNESdev Wiki, "PPU
/// registers", BGMODE): `S3` is an object of priority 3, and `1H` and `1L` are BG1 with
/// the tile's priority bit set and clear.
const ORDERS: [(u8, u8, &[&str]); 11] = [
    (0x00, 0, &["S3", "1H", "2H", "S2", "1L", "2L", "S1", "3H", "4H", "S0", "3L", "4L"]),
    (0x01, 0, &["S3", "1H", "2H", "S2", "1L", "2L", "S1", "3H", "S0", "3L"]),
    (0x09, 0, &["3H", "S3", "1H", "2H", "S2", "1L", "2L", "S1", "S0", "3L"]),
    (0x02, 0, &["S3", "1H", "S2", "2H", "S1", "1L", "S0", "2L"]),
    // Bit 3 is only for mode 1.
    (0x0A, 0, &["S3", "1H", "S2", "2H", "S1", "1L", "S0", "2L"]),
    (0x03, 0, &["S3", "1H", "S2", "2H", "S1", "1L", "S0", "2L"]),
    (0x04, 0, &["S3", "1H", "S2", "2H", "S1", "1L", "S0", "2L"]),
    (0x05, 0, &["S3", "1H", "S2", "2H", "S1", "1L", "S0", "2L"]),
    (0x06, 0, &["S3", "1H", "S2", "S1", "1L", "S0"]),
    (0x07, 0, &["S3", "S2", "S1", "1L", "S0"]),
    (0x07, 0x40, &["S3", "S2", "2H", "S1", "1L", "S0", "2L"]),
];

/// The layer's number (4 for objects) and the priority.
fn parse(name: &str) -> (u8, u8) {
    match name.as_bytes() {
        [b'S', priority] => (4, priority - b'0'),
        [layer, priority] => (layer - b'1', u8::from(*priority == b'H')),
        _ => unreachable!(),
    }
}

/// Fills a layer. All its pixels are palette entry 1 of the palette with the layer's
/// number.
fn place(bench: &mut Bench, (layer, priority): (u8, u8)) {
    if layer == 4 {
        bench.object(0, [96, 99, 0, priority << 4], 0);
    } else {
        let entry = u16::from(priority) << 13 | u16::from(layer) << 10;
        bench.vram(0x400 * u16::from(layer), &[entry; 1024]);
    }
}

/// The picture at an object's place with only these two things. The first bit of what is
/// returned says whether the pixel is BG1's, which alone has math.
fn seen(bgmode: u8, setini: u8, names: [&str; 2]) -> u16 {
    let mut bench = Bench::new();
    let things = names.map(parse);
    if bgmode & 7 == 7 {
        // One map gives both layers. Bit 7 of its pixels is BG2's priority.
        let high = things.contains(&(1, 1));
        bench.vram(0, &[if high { 0x8100 } else { 0x0100 }; 64]);
        bench.vram(64, &[0; 0x4000 - 64]);
        bench.set_word(0x1B, 0x0100);
        bench.set_word(0x1E, 0x0100);
        for thing in things.into_iter().filter(|thing| thing.0 == 4) {
            place(&mut bench, thing);
        }
    } else {
        for thing in things {
            place(&mut bench, thing);
        }
    }
    // One tile for everything. Its first plane has all bits set, and the others none.
    bench.tile(0x4000, 8, |_, _| 1);
    bench.set(0x01, 0x02);
    for (layer, map) in (0x07..=0x0A).enumerate() {
        bench.set(map, (layer as u8) << 2);
    }
    bench.set(0x0B, 0x44);
    bench.set(0x0C, 0x44);
    bench.set(0x05, bgmode);
    bench.set(0x33, setini);
    let layers = things.iter().fold(0, |layers, thing| layers | 1 << thing.0);
    bench.set(0x2C, layers);
    bench.set(0x2D, layers);
    // Blue is added to BG1.
    bench.set(0x31, 0x01);
    bench.set(0x32, 0x9F);
    let shown = bench.show();
    // In modes 5 and 6, the main screen has the odd pixels. Tiles are two wide there, and
    // only the first of them has pixels.
    let x = if shown.rows[0].len() == 512 { 193 } else { 96 };
    shown.at(x, 102)
}

/// The colour of a thing in front: its palette entry, and blue for BG1.
fn colour(bgmode: u8, name: &str, others: &str) -> u16 {
    let (layer, _) = parse(name);
    let palette = u16::from(layer);
    let colours = match (bgmode & 7, layer) {
        (_, 4) => return 129,
        (0, _) => 32 + 4,
        (1, 2) | (4 | 5, 1) => 4,
        (3 | 4, 0) => 0,
        (7, _) => {
            // BG1's palette entry has BG2's priority bit.
            let bit_7 = if layer == 0 && others == "2H" { 0x80 } else { 0 };
            return (1 + bit_7) | if layer == 0 { 31 << 10 } else { 0 };
        }
        _ => 16,
    };
    (1 + palette * colours) | if layer == 0 { 31 << 10 } else { 0 }
}

#[test]
fn each_thing_is_in_front_of_those_after_it_in_the_modes_order() {
    for (bgmode, setini, order) in ORDERS {
        for (i, front) in order.iter().enumerate() {
            for back in &order[i + 1..] {
                let same_layer = parse(front).0 == parse(back).0;
                // Mode 7's BG1 and BG2 are from the same pixels, so only one of BG2's
                // priorities can be there.
                if same_layer {
                    continue;
                }
                let found = seen(bgmode, setini, [front, back]);
                let expected = colour(bgmode, front, back);
                assert_eq!(
                    found, expected,
                    "BGMODE ${bgmode:02X}, SETINI ${setini:02X}: {front} before {back}"
                );
            }
        }
    }
}

#[test]
fn layers_that_a_mode_does_not_have_are_not_shown() {
    for (bgmode, layer) in [(1, 3), (2, 2), (3, 2), (4, 3), (5, 2), (6, 1), (6, 2), (7, 1)] {
        let mut bench = Bench::new();
        bench.vram(0, &[0; 1024]);
        bench.tile(0x4000, 8, |_, _| 1);
        bench.vram(0x7000, &[0x2000; 1024]);
        for map in 0x07..=0x0A {
            bench.set(map, 0x70);
        }
        bench.set(0x0B, 0x44);
        bench.set(0x0C, 0x44);
        bench.set(0x05, bgmode);
        bench.set(0x2C, 1 << layer);
        bench.colour(0, 0x1234);
        let shown = bench.show();
        assert!(shown.rows.iter().flatten().all(|&colour| colour == 0x1234), "mode {bgmode}");
    }
}
