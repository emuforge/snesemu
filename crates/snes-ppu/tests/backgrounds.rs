//! Backgrounds: their tiles, maps and scrolls, offsets for each tile, mosaic, high
//! resolution and interlace. Colours are the numbers of CGRAM's entries.

mod common;

use common::{Bench, rgb};
use snes_ppu::Beam;

/// Where the maps are, and where the tiles are (as words).
const MAP: u16 = 0x0000;
const TILES: u16 = 0x4000;

/// A layer 1 with `planes` bits for each pixel in this mode, that has its map and tiles
/// at these places. Nothing is in them yet.
fn layer_1(bgmode: u8) -> Bench {
    let mut bench = Bench::new();
    bench.set(0x05, bgmode);
    bench.set(0x0B, 0x44);
    bench.set(0x0C, 0x44);
    bench.set(0x2C, 1);
    bench
}

/// Pixels that tell all places in a tile of 8x8 apart, for 8 planes, but none is 0.
fn place_in_tile(x: usize, y: usize) -> u8 {
    (y * 8 + x + 1) as u8
}

#[test]
fn each_depth_takes_its_colours_from_its_palette() {
    // BGMODE, layer, planes, and the first colour of palette 5.
    let cases = [
        (0, 0, 2, 5 * 4),
        (0, 1, 2, 32 + 5 * 4),
        (0, 2, 2, 64 + 5 * 4),
        (0, 3, 2, 96 + 5 * 4),
        (1, 0, 4, 5 * 16),
        (1, 1, 4, 5 * 16),
        (1, 2, 2, 5 * 4),
        (2, 1, 4, 5 * 16),
        (3, 0, 8, 0),
        (3, 1, 4, 5 * 16),
        (4, 0, 8, 0),
        (4, 1, 2, 5 * 4),
    ];
    for (mode, layer, planes, palette) in cases {
        let mut bench = layer_1(mode);
        let mask = ((1u16 << planes) - 1) as u8;
        bench.tile(TILES + 3 * planes as u16 * 4, planes, |x, y| place_in_tile(x, y) & mask);
        bench.vram(MAP, &[3 | 5 << 10; 1024]);
        bench.set(0x2C, 1 << layer);
        let shown = bench.show();
        for y in 0..20 {
            for x in 0..20 {
                // Line 1 is the second line of the layer.
                let pixel = u16::from(place_in_tile(x % 8, (y + 1) % 8) & mask);
                let expected = if pixel == 0 { 0 } else { palette + pixel };
                assert_eq!(shown.at(x, y), expected, "mode {mode}, layer {layer}: {x}, {y}");
            }
        }
    }
}

#[test]
fn tiles_are_flipped_whole_whatever_their_size() {
    for large in [false, true] {
        for flips in 0..4u16 {
            let mut bench = layer_1(if large { 0x13 } else { 0x03 });
            // Tile 0x3FF with the ones beside and below it, which go on at tile 0.
            for (tile, first) in [(0x3FF, 0), (0x000, 64), (0x00F, 128), (0x010, 192)] {
                // With 8 planes, not all 1024 tiles fit, and their addresses repeat.
                let address = (u32::from(TILES) + tile * 32) % 0x8000;
                bench.tile(address as u16, 8, |x, y| (first + y * 8 + x) as u8 | 1);
            }
            bench.vram(0x1000, &[0x3FF | flips << 14; 1024]);
            bench.set(0x07, 0x10);
            let shown = bench.show();
            let size = if large { 16 } else { 8 };
            for y in 0..16 {
                for x in 0..16 {
                    let flip = |at: usize, flip: u16| {
                        let at = at % size;
                        if flips & flip != 0 { size - 1 - at } else { at }
                    };
                    let (u, v) = (flip(x, 1), flip(y + 1, 2));
                    let expected = (v / 8 * 128 + u / 8 * 64 + v % 8 * 8 + u % 8) | 1;
                    let found = usize::from(shown.at(x, y));
                    assert_eq!(found, expected, "large {large}, flips {flips}: {x}, {y}");
                }
            }
        }
    }
}

/// The map (A is 0) and its entry that are at the top left of the picture with a scroll.
/// Line 1 is the first of the picture, so the vertical one is a line less.
fn first_entry(bgmode: u8, size: u8, hofs: u16, vofs: u16) -> (u16, u16) {
    let mut bench = layer_1(bgmode);
    // Each of the 4096 entries of the four maps has a number. Each picture shows one bit
    // of the number, as tile 0 or 1.
    for tile in 0..2 {
        bench.tile(TILES + tile * 8, 2, |_, _| 1 + tile as u8);
    }
    // Large tiles are made of these too.
    for tile in [16, 17] {
        bench.tile(TILES + tile * 8, 2, |_, _| 1 + (tile - 16) as u8);
    }
    let mut value = 0;
    for bit in 0..12 {
        let words: Vec<u16> = (0..4096).map(|entry| entry >> bit & 1).collect();
        bench.vram(MAP, &words);
        bench.set(0x07, size);
        bench.set_word(0x0D, hofs);
        bench.set_word(0x0E, vofs.wrapping_sub(1) & 0x3FF);
        bench.set(0x00, 0x0F);
        let shown = bench.finish();
        value |= (shown.at(0, 0) - 1) << bit;
        bench.ppu.start_frame();
        bench.ppu.write(0x00, 0x80, Beam::new(0, 0));
    }
    (value / 1024, value % 1024)
}

#[test]
fn maps_are_beside_and_below_each_other_as_chosen() {
    for large in [false, true] {
        let mode = if large { 0x10 } else { 0x00 };
        let size = if large { 16 } else { 8 };
        // For each size: the map in the first quarter, to its right, below it, and both.
        for (setting, maps) in
            [(0, [0, 0, 0, 0]), (1, [0, 1, 0, 1]), (2, [0, 0, 1, 1]), (3, [0, 1, 2, 3])]
        {
            for (quarter, map) in maps.into_iter().enumerate() {
                let x = (quarter as u16 % 2 * 32 + 7) * size;
                let y = (quarter as u16 / 2 * 32 + 20) * size;
                let found = first_entry(mode, setting, x, y);
                assert_eq!(found, (map, 20 * 32 + 7), "{setting}, quarter {quarter}, {large}");
            }
        }
    }
}

#[test]
fn a_scroll_moves_the_layer_by_pixels() {
    let mut bench = layer_1(3);
    bench.tile(TILES, 8, place_in_tile);
    bench.vram(MAP, &[0; 1024]);
    bench.set_word(0x0D, 0x3FF);
    bench.set_word(0x0E, 5);
    let shown = bench.show();
    for (x, y) in [(0, 0), (1, 0), (200, 100), (255, 223)] {
        let expected = u16::from(place_in_tile((x + 7) % 8, (y + 6) % 8));
        assert_eq!(shown.at(x, y), expected, "{x}, {y}");
    }
}

#[test]
fn a_write_in_a_line_changes_it_from_that_dot_on() {
    let mut bench = layer_1(0);
    bench.set(0x2C, 0);
    bench.colour(0, 100);
    bench.set(0x00, 0x0F);
    let ppu = &mut bench.ppu;
    // Line 10 is the row 9. Clock 88 is the first dot, and each has 4.
    ppu.write(0x21, 0, Beam::new(10, 0));
    ppu.write(0x22, 200, Beam::new(10, 0));
    ppu.write(0x22, 0, Beam::new(10, 88 + 50 * 4));
    ppu.write(0x00, 0x8F, Beam::new(10, 88 + 60 * 4 - 3));
    ppu.write(0x00, 0x0F, Beam::new(10, 88 + 70 * 4 + 1));
    let shown = bench.finish();
    let row = &shown.rows[9];
    assert_eq!(shown.rows[8], [100; 256]);
    assert_eq!(row[..50], [100; 50]);
    assert_eq!(row[50..60], [200; 10]);
    assert_eq!(row[60..71], [0; 11]);
    assert_eq!(row[71..], [200; 185]);
    assert_eq!(shown.rows[10], [200; 256]);
}

// Offset-per-tile.

/// Mode 2, 4 or 6 with BG1 whose tiles have their column and row as colours, and BG3's
/// map at $1000 with `rows` for its first rows.
fn offsets(mode: u8, rows: [[u16; 32]; 2]) -> Bench {
    let mut bench = layer_1(mode);
    let planes = if mode == 4 { 8 } else { 4 };
    let words = planes as u16 * 4;
    let wide = if mode == 6 { 2 } else { 1 };
    // Tile n has the colour n, and in mode 6 it is two tiles wide.
    for tile in 1..16 {
        for half in 0..wide {
            let number = tile * wide + half;
            bench.tile(TILES + number * words, planes, |_, _| tile as u8);
        }
    }
    // The tile depends on the column, and the palette on the row.
    let map = (0..1024).map(|entry| ((entry % 15 + 1) * wide) | ((entry / 32 % 8) << 10));
    let map = map.map(|entry| if mode == 4 { entry & 0x3FF } else { entry });
    bench.vram(MAP, &map.collect::<Vec<_>>());
    bench.vram(0x1000, &rows.concat());
    bench.set(0x09, 0x10);
    // In mode 6, the even pixels are the sub screen's.
    bench.set(0x2D, 1);
    bench
}

/// The colour of an entry of that map.
fn entry_colour(column: u16, row: u16) -> u16 {
    ((row % 32 * 32 + column % 32) % 15 + 1) | (row % 8 * 16)
}

#[test]
fn offsets_replace_the_scroll_of_each_column_but_the_first() {
    for mode in [2, 6] {
        let mut horizontal = [0; 32];
        let mut vertical = [0; 32];
        // The first entry is for the second column. Its low three bits do not matter.
        horizontal[0] = 0x2000 | (3 * 8 + 5);
        vertical[1] = 0x2000 | 40;
        // This is for BG2 only.
        horizontal[2] = 0x4000 | 80;
        vertical[2] = 0x4000 | 80;
        let mut bench = offsets(mode, [horizontal, vertical]);
        bench.set_word(0x0D, 2 * 8 + 3);
        bench.set_word(0x0E, 7);
        let shown = bench.show();
        let width = shown.rows[0].len() / 256;
        // The first row of the picture is line 8 of the layer, which is the row 1 of its
        // map. The fine scroll stays 3, so the second column starts at x = 5.
        let at = |x: usize| shown.at(x * width, 0);
        assert_eq!(at(4), entry_colour(2, 1), "mode {mode}");
        assert_eq!(at(5), entry_colour(1 + 3, 1), "mode {mode}");
        assert_eq!(at(12), entry_colour(1 + 3, 1), "mode {mode}");
        assert_eq!(at(13), entry_colour(2 + 2, 5), "mode {mode}: line 41 is in row 5");
        assert_eq!(at(21), entry_colour(3 + 2, 1), "mode {mode}");
    }
}

#[test]
fn mode_4_has_one_offset_that_says_which_it_is() {
    let mut entries = [0; 32];
    entries[0] = 0x2000 | (3 * 8);
    entries[1] = 0xA000 | 40;
    let mut bench = offsets(4, [entries, [0x2000 | 100; 32]]);
    let shown = bench.show();
    // With 256 colours, there are no palettes.
    let colour = |column: u16, row: u16| entry_colour(column, row) & 15;
    assert_eq!(shown.at(0, 0), colour(0, 0));
    assert_eq!(shown.at(8, 0), colour(1 + 3, 0));
    assert_eq!(shown.at(16, 0), colour(2, 5));
    assert_eq!(shown.at(24, 0), colour(3, 0));
}

#[test]
fn bg3s_scroll_chooses_the_offsets_in_steps_of_tiles() {
    let mut rows = [[0; 32]; 2];
    rows[1][4] = 0x2000 | 48;
    let mut bench = offsets(2, rows);
    // BG3 starts at its column 4 and its row 1. So the entries are horizontal ones.
    bench.set_word(0x11, 4 * 8 + 7);
    bench.set_word(0x12, 8 + 7);
    let shown = bench.show();
    assert_eq!(shown.at(8, 0), entry_colour(1 + 6, 0));
    // With large tiles on BG3, both offsets come from the same entry.
    let mut rows = [[0; 32]; 2];
    rows[0][0] = 0x2000 | 48;
    let mut bench = offsets(2, rows);
    bench.set(0x05, 0x42);
    let shown = bench.show();
    assert_eq!(shown.at(8, 0), entry_colour(1 + 6, 6));
    assert_eq!(shown.at(16, 0), entry_colour(2 + 6, 6));
    assert_eq!(shown.at(24, 0), entry_colour(3, 0));
}

// Mosaic.

#[test]
fn mosaic_shows_the_upper_left_pixel_of_each_block() {
    let mut bench = layer_1(3);
    bench.tile(TILES, 8, place_in_tile);
    bench.vram(MAP, &[0; 1024]);
    bench.set_word(0x0D, 3);
    bench.set(0x06, 0x41);
    let shown = bench.show();
    for (x, y) in [(0, 0), (4, 0), (5, 4), (7, 5), (254, 9), (255, 223)] {
        let expected = place_in_tile((x / 5 * 5 + 3) % 8, (y / 5 * 5 + 1) % 8);
        assert_eq!(shown.at(x, y), u16::from(expected), "{x}, {y}");
    }
}

#[test]
fn a_new_mosaic_size_starts_after_the_block_that_has_begun() {
    let mut bench = layer_1(3);
    bench.tile(TILES, 8, |_, y| y as u8 + 1);
    bench.vram(MAP, &[0; 1024]);
    bench.set(0x06, 0x31);
    bench.set(0x00, 0x0F);
    // The blocks of 4 start with the rows 0, 4 and 8. Row 5 is line 6.
    bench.ppu.write(0x06, 0x21, Beam::new(6, 1200));
    let shown = bench.finish();
    let starts = [0, 0, 0, 0, 4, 4, 4, 4, 8, 8, 8, 11, 11, 11, 14];
    for (y, start) in starts.into_iter().enumerate() {
        assert_eq!(shown.at(0, y), (start + 1) % 8 + 1, "row {y}");
    }
}

// High resolution and interlace.

/// Mode 5, where a tile has its 16 columns as colours, with 16 lines that add nothing.
fn mode_5() -> Bench {
    let mut bench = layer_1(0x05);
    for half in 0..2 {
        bench.tile(TILES + half * 16, 4, |x, _| (half as usize * 8 + x) as u8);
    }
    bench.vram(MAP, &[0; 1024]);
    bench.set(0x2D, 1);
    bench
}

#[test]
fn modes_5_and_6_show_16_pixels_of_a_tile_where_others_show_8() {
    for mode in [5, 6] {
        for flip in [false, true] {
            let mut bench = mode_5();
            bench.set(0x05, mode);
            bench.vram(MAP, &[if flip { 0x4000 } else { 0 }; 1024]);
            // The scroll is in pixels of the 256.
            bench.set_word(0x0D, 1);
            let shown = bench.show();
            assert_eq!(shown.rows[0].len(), 512);
            for x in 0..512 {
                let column = (x + 2) % 16;
                let expected = if flip { 15 - column } else { column };
                assert_eq!(usize::from(shown.at(x, 50)), expected, "mode {mode}, {flip}: {x}");
            }
        }
    }
}

#[test]
fn the_sub_screen_has_the_even_pixels_of_the_512() {
    let mut bench = mode_5();
    bench.set(0x2D, 0);
    bench.colour(0, 999);
    let shown = bench.show();
    assert_eq!(shown.rows[0][..6], [999, 1, 999, 3, 999, 5]);

    // Pseudo-hires has the same pixels of a layer on both screens.
    let mut bench = layer_1(3);
    bench.tile(TILES, 8, place_in_tile);
    bench.vram(MAP, &[0; 1024]);
    bench.tile(TILES + 64, 4, |_, _| 5);
    bench.vram(0x1000, &[4; 1024]);
    bench.set(0x08, 0x10);
    bench.set(0x2D, 2);
    bench.set(0x33, 0x08);
    let shown = bench.show();
    assert_eq!(shown.rows[7][..6], [5, 1, 5, 2, 5, 3]);
}

#[test]
fn mosaic_in_modes_5_and_6_shows_even_pixels_on_both_screens_even_with_size_1() {
    let mut bench = mode_5();
    bench.set(0x06, 0x01);
    let shown = bench.show();
    assert_eq!(shown.rows[0][..6], [0, 0, 2, 2, 4, 4]);
    let mut bench = mode_5();
    bench.set(0x06, 0x11);
    let shown = bench.show();
    assert_eq!(shown.rows[0][..10], [0, 0, 0, 0, 4, 4, 4, 4, 8, 8]);
}

#[test]
fn a_line_that_changes_to_high_resolution_keeps_what_it_has() {
    let mut bench = mode_5();
    bench.set(0x05, 0x00);
    bench.set(0x2C, 0);
    bench.set(0x2D, 0);
    bench.colour(0, 777);
    bench.set(0x00, 0x0F);
    let at = |x: u16| Beam::new(20, 88 + x * 4);
    bench.ppu.write(0x33, 0x08, at(100));
    bench.ppu.write(0x33, 0x00, at(200));
    let shown = bench.finish();
    // All rows are 512 wide, and their low resolution pixels are doubled.
    assert!(shown.rows.iter().all(|row| row[..] == [777; 512]));
}

#[test]
fn interlace_weaves_both_fields() {
    let mut bench = Bench::new();
    bench.set(0x33, 0x01);
    bench.colour(0, 1);
    let first = bench.show();
    // There is no other field yet, so this one is shown twice.
    assert_eq!((first.rows.len(), first.rows[0].len()), (448, 256));
    assert!(first.rows.iter().all(|row| row[0] == 1));

    bench.ppu.start_frame();
    bench.ppu.write(0x00, 0x80, Beam::new(0, 0));
    bench.colour(0, 2);
    let second = bench.show();
    assert!(second.rows.iter().enumerate().all(|(y, row)| row[0] == 1 + y as u16 % 2));

    bench.ppu.start_frame();
    bench.ppu.write(0x33, 0x00, Beam::new(0, 0));
    assert_eq!(bench.finish().rows.len(), 224);
}

#[test]
fn interlace_shows_twice_as_many_lines_in_mode_5() {
    for mosaic in [0x00, 0x01, 0x11] {
        let mut bench = mode_5();
        bench.tile(TILES, 4, |_, y| y as u8 + 1);
        bench.set(0x33, 0x01);
        bench.set(0x06, mosaic);
        bench.show();
        bench.ppu.start_frame();
        let shown = bench.finish();
        for y in 0..32 {
            // Line 1 has the lines 2 and 3 of the layer. With mosaic, both fields have
            // the first line of their block.
            let line = match mosaic {
                0x00 => y + 2,
                0x01 => y / 2 * 2 + 2,
                _ => y / 4 * 4 + 2,
            };
            assert_eq!(usize::from(shown.at(0, y)), line % 8 + 1, "mosaic {mosaic}: row {y}");
        }
    }
}

// Direct colour.

#[test]
fn direct_colour_is_made_from_the_pixel_and_the_palette_bits() {
    let mut bench = layer_1(3);
    bench.tile(TILES, 8, |x, _| if x == 0 { 0 } else { 0b1001_0110 });
    bench.vram(MAP, &[0b101 << 10; 1024]);
    bench.set(0x30, 0x01);
    bench.colour(0, 1234);
    let shown = bench.show();
    assert_eq!(shown.at(0, 0), 1234);
    assert_eq!(shown.at(1, 0), rgb(0b11010, 0b01000, 0b10100));
}

#[test]
fn direct_colour_is_only_for_layers_with_256_colours() {
    for (mode, layer) in [(1, 0), (3, 1)] {
        let mut bench = layer_1(mode);
        bench.tile(TILES, 4, |_, _| 7);
        bench.vram(MAP, &[2 << 10; 1024]);
        bench.set(0x2C, 1 << layer);
        bench.set(0x30, 0x01);
        assert_eq!(bench.show().at(0, 0), 2 * 16 + 7);
    }
}
