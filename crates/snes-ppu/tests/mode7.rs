//! Mode 7. Colours are the numbers of CGRAM's entries.

mod common;

use common::{Bench, rgb};

/// The texel that is at a place in the map. It is never 0, and depends on the tile and
/// the place in it.
fn texel(x: i64, y: i64) -> u16 {
    let (x, y) = (x.rem_euclid(1024), y.rem_euclid(1024));
    let tile = tile(x / 8, y / 8);
    texel_of(tile, x % 8, y % 8)
}

fn tile(column: i64, row: i64) -> i64 {
    (column * 7 + row * 13) % 256
}

fn texel_of(tile: i64, x: i64, y: i64) -> u16 {
    ((tile * 31 + x * 3 + y * 29) % 255 + 1) as u16
}

/// Mode 7 with that map, and a matrix, scroll and centre.
fn mode_7(matrix: [i32; 4], scroll: [i32; 2], centre: [i32; 2]) -> Bench {
    let mut bench = Bench::new();
    let words = (0..0x4000).map(|address| {
        let map = tile(address % 128, address / 128) as u16;
        map | texel_of(address / 64, address % 8, address / 8 % 8) << 8
    });
    bench.vram(0, &words.collect::<Vec<_>>());
    let values = [(0x1B, matrix[0]), (0x1C, matrix[1]), (0x1D, matrix[2]), (0x1E, matrix[3])];
    for (reg, value) in values {
        bench.set_word(reg, (value as i16).cast_unsigned());
    }
    for (reg, value) in [(0x0D, scroll[0]), (0x0E, scroll[1]), (0x1F, centre[0]), (0x20, centre[1])]
    {
        bench.set_word(reg, value as u16 & 0x1FFF);
    }
    bench.set(0x05, 7);
    bench.set(0x2C, 1);
    bench
}

#[test]
fn the_identity_matrix_shows_the_map_at_its_scroll() {
    for scroll in [[0, 0], [100, 300], [-5, -9], [1000, 1020]] {
        let shown = mode_7([0x100, 0, 0, 0x100], scroll, [0, 0]).show();
        for (x, y) in [(0, 0), (7, 3), (128, 112), (255, 223)] {
            // Scrolls are clipped to 10 bits and a sign. Line 1 is first.
            let (map_x, map_y) =
                (x as i64 + i64::from(scroll[0]), y as i64 + 1 + i64::from(scroll[1]));
            assert_eq!(shown.at(x, y), texel(map_x, map_y), "{scroll:?}: {x}, {y}");
        }
    }
}

#[test]
fn the_screen_is_flipped_as_chosen() {
    for flips in 0..4u8 {
        let mut bench = mode_7([0x100, 0, 0, 0x100], [0, 0], [0, 0]);
        bench.set(0x1A, flips);
        let shown = bench.show();
        for (x, y) in [(0, 0), (9, 100), (255, 223)] {
            let map_x = if flips & 1 != 0 { 255 - x } else { x } as i64;
            let map_y = if flips & 2 != 0 { 255 - (y + 1) } else { y + 1 } as i64;
            assert_eq!(shown.at(x, y), texel(map_x, map_y), "flips {flips}: {x}, {y}");
        }
    }
}

#[test]
fn products_lose_the_documented_bits() {
    // These give another pixel somewhere when the products are exact, or when the scroll
    // minus the centre keeps all its bits.
    let cases = [
        ([0x0123, 0x0077, -0x0077, 0x0123], [301, -77], [128, 112]),
        ([-0x0105, 0x0033, 0x0021, 0x00FF], [-4000, 3000], [100, -100]),
        ([0x0355, -0x0299, 0x0211, -0x0333], [4095, -4096], [-4096, 4095]),
        ([0x7FFF, -0x8000, 0x7001, -0x7FFF], [513, 1027], [-3, 1]),
    ];
    let mut clipped = 0;
    let mut cut = 0;
    for (matrix, scroll, centre) in cases {
        let shown = mode_7(matrix, scroll, centre).show();
        let [a, b, c, d] = matrix.map(i64::from);
        let distance = [0, 1].map(|axis| i64::from(scroll[axis] - centre[axis]));
        // "AND NOT 1C00h, and if it was below 0, OR 1C00h" (fullsnes).
        let clip = |value: i64| if value < 0 { -1024 + (value & 1023) } else { value & 1023 };
        let place = |exact_distance: bool, exact_products: bool, x: i64, line: i64| {
            let [dx, dy] = if exact_distance { distance } else { distance.map(clip) };
            let cut = |value: i64| if exact_products { value } else { value.div_euclid(64) * 64 };
            let at = |p: i64, q: i64, centre: i32| {
                let start = cut(p * dx) + cut(q * dy) + cut(q * line) + i64::from(centre) * 256;
                (start + p * x).div_euclid(256)
            };
            texel(at(a, b, centre[0]), at(c, d, centre[1]))
        };
        for y in (0..224).step_by(5) {
            for x in (0..256).step_by(3) {
                let (column, line) = (x as i64, y as i64 + 1);
                let expected = place(false, false, column, line);
                assert_eq!(shown.at(x, y), expected, "{matrix:X?}: {x}, {y}");
                clipped += usize::from(place(true, false, column, line) != expected);
                cut += usize::from(place(false, true, column, line) != expected);
            }
        }
    }
    assert!(clipped > 100 && cut > 100, "the cases show nothing: {clipped}, {cut}");
}

#[test]
fn outside_of_the_map_is_the_map_again_nothing_or_the_first_tile() {
    for select in 0..4u8 {
        let mut bench = mode_7([0x100, 0, 0, 0x100], [1000, -20], [0, 0]);
        bench.set(0x1A, select << 6);
        let shown = bench.show();
        // To the right, above, and both. The last one is inside.
        for (x, y) in [(40, 60), (3, 5), (100, 2), (10, 100)] {
            let (map_x, map_y) = (1000 + x as i64, y as i64 + 1 - 20);
            let inside = map_x < 1024 && map_y >= 0;
            let expected = match select {
                2 if !inside => 0,
                3 if !inside => texel_of(0, map_x.rem_euclid(8), map_y.rem_euclid(8)),
                _ => texel(map_x, map_y),
            };
            assert_eq!(shown.at(x, y), expected, "{select}: {x}, {y}");
        }
    }
}

#[test]
fn extbg_has_7_bits_of_colour_on_bg2_and_is_never_direct() {
    let mut bench = mode_7([0x100, 0, 0, 0x100], [0, 0], [0, 0]);
    bench.vram(0, &[0x0500, 0x8500, 0x8000, 0x0000]);
    // Only the first row of tile 0 is used, as the scroll is -1.
    bench.set_word(0x0E, 0x1FFF);
    bench.set(0x33, 0x40);
    bench.set(0x2C, 2);
    bench.set(0x30, 1);
    bench.colour(0, 999);
    let shown = bench.show();
    assert_eq!(shown.rows[0][..4], [5, 5, 999, 999]);
    bench.ppu.start_frame();
    bench.ppu.write(0x2C, 1, snes_ppu::Beam::new(0, 0));
    let shown = bench.finish();
    let direct = |texel: u16| rgb((texel & 7) * 4, (texel >> 3 & 7) * 4, (texel >> 6) * 8);
    assert_eq!(shown.rows[0][..4], [direct(5), direct(0x85), direct(0x80), 999]);
}

#[test]
fn bg2s_mosaic_is_vertical_by_bg1s_bit_and_horizontal_by_its_own() {
    for enabled in 0..4u8 {
        for layer in 0..2 {
            let mut bench = mode_7([0x100, 0, 0, 0x100], [0, 0], [0, 0]);
            bench.set(0x33, 0x40);
            bench.set(0x06, 0x30 | enabled);
            bench.set(0x2C, 1 << layer);
            let shown = bench.show();
            let horizontal = enabled & (1 << layer) != 0;
            let vertical = enabled & 1 != 0;
            for (x, y) in [(0, 0), (5, 6), (6, 5), (103, 99)] {
                let map_x = if horizontal { x / 4 * 4 } else { x } as i64;
                let map_y = if vertical { y / 4 * 4 + 1 } else { y + 1 } as i64;
                let expected = texel(map_x, map_y);
                let expected = if layer == 1 { expected & 0x7F } else { expected };
                assert_eq!(shown.at(x, y), expected, "{enabled}, layer {layer}: {x}, {y}");
            }
        }
    }
}
