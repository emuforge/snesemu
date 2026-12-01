//! Objects: their sizes and tiles, what is in front, and how many there can be on a line.

mod common;

use common::{Bench, START};
use snes_ppu::Beam;

/// Objects only, with tiles that all have the colour 1 + their number modulo 15.
fn objects(obsel: u8) -> Bench {
    let mut bench = Bench::new();
    for tile in 0..512 {
        bench.tile(tile * 16, 4, |_, _| (tile % 15 + 1) as u8);
    }
    bench.set(0x01, obsel);
    bench.set(0x2C, 0x10);
    bench
}

/// STAT77's time over and range over flags.
fn flags(bench: &mut Bench, at: Beam) -> (bool, bool) {
    let value = bench.ppu.read(0x3E, at, 0);
    (value & 0x80 != 0, value & 0x40 != 0)
}

#[test]
fn objects_have_the_sizes_that_are_chosen() {
    let sizes = [
        [(8, 8), (16, 16)],
        [(8, 8), (32, 32)],
        [(8, 8), (64, 64)],
        [(16, 16), (32, 32)],
        [(16, 16), (64, 64)],
        [(32, 32), (64, 64)],
        [(16, 32), (32, 64)],
        [(16, 32), (32, 32)],
    ];
    for (setting, sizes) in (0..).zip(sizes) {
        for (large, (width, height)) in (0..).zip(sizes) {
            let mut bench = objects(setting << 5);
            bench.object(0, [100, 50, 0, 0], large << 1);
            let shown = bench.show();
            // An object's first line is the row of its y.
            let seen = |x: usize, y: usize| shown.at(x, y) != 0;
            assert!(seen(100, 50) && seen(99 + width, 49 + height), "{setting}, {large}");
            assert!(!seen(99, 50) && !seen(100, 49), "{setting}, {large}");
            assert!(!seen(100 + width, 50) && !seen(100, 50 + height), "{setting}, {large}");
        }
    }
}

/// The tile that each 8x8 part of an object of 32 pixels shows, as a colour.
fn parts(bytes: [u8; 4], obsel: u8, extra: u8, rows: usize) -> Vec<Vec<u16>> {
    let mut bench = objects(obsel);
    bench.object(0, bytes, extra);
    let shown = bench.show();
    let part = |row: usize, column: usize| shown.at(104 + column * 8, 54 + row * 8);
    (0..rows).map(|row| (0..4).map(|column| part(row, column)).collect()).collect()
}

/// The colour of a tile. Objects' palettes start at 128.
fn colour(tile: u16) -> u16 {
    128 + tile % 15 + 1
}

#[test]
fn tiles_go_on_within_their_row_and_their_table() {
    // Tile $1FE of a 32x32 object, from Super Famicom Development Wiki, "Sprites".
    let expected = [
        [0x1FE, 0x1FF, 0x1F0, 0x1F1],
        [0x10E, 0x10F, 0x100, 0x101],
        [0x11E, 0x11F, 0x110, 0x111],
        [0x12E, 0x12F, 0x120, 0x121],
    ];
    let found = parts([100, 50, 0xFE, 1], 0x20, 2, 4);
    assert_eq!(found, expected.map(|row| row.map(colour).to_vec()));
}

#[test]
fn flips_are_of_the_whole_object_but_of_each_half_of_a_high_one() {
    let tile = |row: u16, column: u16| colour(row * 16 + column);
    let found = parts([100, 50, 0, 0xC0], 0x20, 2, 4);
    let expected: Vec<Vec<u16>> =
        (0..4).map(|row| (0..4).map(|column| tile(3 - row, 3 - column)).collect()).collect();
    assert_eq!(found, expected);

    // Rows "01234567" become "32107654" in one of 32x64.
    let found = parts([100, 50, 0, 0x80], 0xC0, 2, 8);
    let rows: Vec<u16> = found.iter().map(|row| row[0]).collect();
    assert_eq!(rows, [3, 2, 1, 0, 7, 6, 5, 4].map(|row| tile(row, 0)));
}

#[test]
fn the_tables_are_where_obsel_says() {
    for (base, gap) in [(0u32, 0u32), (1, 0), (1, 2), (3, 3), (4, 1), (7, 3)] {
        for second in [false, true] {
            let mut bench = Bench::new();
            let address = (base << 13) + if second { (gap + 1) << 12 } else { 0 } + 5 * 16;
            bench.tile((address & 0x7FFF) as u16, 4, |_, _| 9);
            bench.set(0x01, (gap << 3 | base) as u8);
            bench.set(0x2C, 0x10);
            bench.object(0, [100, 50, 5, u8::from(second)], 0);
            assert_eq!(bench.show().at(100, 50), 128 + 9, "{base}, {gap}, {second}");
        }
    }
}

#[test]
fn the_first_object_is_seen_whatever_the_priority_of_those_behind_it() {
    let mut bench = objects(0);
    // BG1 has priority 1 in mode 1, so it is between objects of priority 2 and 3.
    bench.tile(0x6000 + 16, 4, |_, _| 5);
    bench.vram(0x5000, &[0x2001; 1024]);
    bench.set(0x05, 1);
    bench.set(0x07, 0x50);
    bench.set(0x0B, 0x06);
    bench.set(0x2C, 0x11);
    bench.object(1, [100, 50, 0, 0x00], 0);
    bench.object(2, [104, 50, 1, 0x30], 0);
    let shown = bench.show();
    assert_eq!(shown.at(100, 50), 5);
    assert_eq!(shown.at(104, 50), 5, "the object of priority 3 is behind the other");
    assert_eq!(shown.at(108, 50), colour(1));
}

#[test]
fn the_oam_address_chooses_the_first_object() {
    for (address, first) in [(0u16, 0), (10, 5), (11, 5), (0x8000 | 10, 5), (0x8000 | 0xFF, 127)] {
        let mut bench = objects(0);
        for object in [4u8, 5, 127] {
            bench.object(object, [100, 50, object % 15, 0], 0);
        }
        bench.oam_address(address);
        let rotates = address & 0x8000 != 0;
        let expected = if rotates { first } else { 4 };
        assert_eq!(bench.show().at(100, 50), colour(expected % 15), "${address:04X}");
    }
}

#[test]
fn the_first_object_follows_the_line_if_the_last_byte_of_one_is_next() {
    // Super Famicom Development Wiki, "Sprites": with all objects at y = 63 and three
    // bytes read from address 0, the objects from 63 to 70 are first on their lines.
    let mut bench = objects(0);
    for object in 0..128 {
        bench.object(object, [100, 63, object % 15, 0], 0);
    }
    bench.oam_address(0x8000);
    // Turning the screen on would load the address again.
    bench.ppu.write(0x00, 0x0F, START);
    for _ in 0..3 {
        bench.ppu.read(0x38, START, 0);
    }
    let shown = bench.finish();
    let found: Vec<u16> = (63..71).map(|y| shown.at(100, y)).collect();
    let expected: Vec<u16> = (63..71).map(|object| colour(object % 15)).collect();
    assert_eq!(found, expected);
}

#[test]
fn only_32_objects_are_on_a_line_and_the_last_ones_are_left_out() {
    for count in [32, 33] {
        let mut bench = objects(0);
        for object in 0..count {
            bench.object(object, [object * 7, 50, object % 15, 0], 0);
        }
        bench.set(0x00, 0x0F);
        assert_eq!(flags(&mut bench, Beam::new(50, 32 * 8)), (false, false));
        // The flag is set at the dot of the 33rd object, which takes two.
        assert_eq!(flags(&mut bench, Beam::new(50, 32 * 8 + 1)), (false, count > 32));
        let shown = bench.finish();
        // Each is in front of the next one, which is 7 pixels further right.
        assert_eq!(shown.at(31 * 7 + 4, 50), colour(31 % 15));
        assert_eq!(shown.at(32 * 7 + 4, 50), 0, "{count} objects");
    }
}

#[test]
fn only_34_tiles_are_on_a_line_and_those_of_the_first_objects_are_left_out() {
    // Nine objects of 32 pixels have 36 tiles. Those that are too many are the last two
    // of the first object, also if it is flipped.
    for flip in [0x00, 0x40] {
        let mut bench = objects(0xA0);
        bench.object(0, [0, 50, 0, flip], 0);
        for object in 1..9 {
            bench.object(object, [100, 50, 0, 0], 0);
        }
        bench.set(0x00, 0x0F);
        assert_eq!(flags(&mut bench, Beam::new(50, 1363)), (false, false));
        assert_eq!(flags(&mut bench, Beam::new(51, 0)), (true, false));
        let shown = bench.finish();
        assert!(shown.at(0, 50) != 0 && shown.at(15, 50) != 0);
        assert_eq!(shown.rows[50][16..32], [0; 16], "flip ${flip:02X}");
    }
}

/// Whether the time over flag is set with `tiles` tiles from others, and one object of 32
/// pixels at this x. Its bit 8 is `high`.
fn time_over(others: u8, x: u8, high: u8) -> bool {
    let mut bench = objects(0xA0);
    for object in 0..others {
        bench.object(object + 1, [100, 50, 0, 0], 0);
    }
    bench.object(0, [x, 50, 0, 0], high);
    bench.set(0x00, 0x0F);
    flags(&mut bench, Beam::new(100, 0)).0
}

#[test]
fn only_tiles_in_the_picture_count_except_from_x_256() {
    // Eight objects have 32 tiles, so there is room for two.
    assert!(!time_over(8, 241, 0), "two tiles are in the picture");
    assert!(time_over(8, 239, 0), "three are");
    assert!(!time_over(8, 240, 1), "from -16, two are");
    assert!(time_over(8, 241, 1), "from -15, three are");
    assert!(!time_over(8, 1, 1), "none of them are from -255");
    assert!(time_over(8, 0, 1), "all count from -256, where none is seen");
}

#[test]
fn objects_outside_of_the_picture_do_not_count_except_from_x_256() {
    for (x, high, counts) in [(0, 1, true), (1, 1, false), (248, 1, false), (249, 1, true)] {
        let mut bench = objects(0);
        for object in 0..32 {
            bench.object(object, [0, 50, 0, 0], 0);
        }
        bench.object(40, [x, 50, 0, 0], high);
        bench.set(0x00, 0x0F);
        assert_eq!(flags(&mut bench, Beam::new(60, 0)).1, counts, "x = {x}, bit 8 = {high}");
    }
}

#[test]
fn the_flags_are_cleared_when_a_frame_starts_with_the_screen_on() {
    for inidisp in [0x0F, 0x8F] {
        let mut bench = objects(0xA0);
        for object in 0..40 {
            bench.object(object, [0, 50, 0, 0], 0);
        }
        bench.set(0x00, 0x0F);
        // They are set with objects off too.
        bench.set(0x2C, 0);
        assert_eq!(flags(&mut bench, Beam::new(225, 0)), (true, true));
        bench.ppu.write(0x00, inidisp, Beam::new(230, 0));
        bench.ppu.start_frame();
        let off = inidisp == 0x8F;
        assert_eq!(flags(&mut bench, Beam::new(0, 0)), (off, off));
    }
}

#[test]
fn objects_go_on_from_the_bottom_to_the_top_of_the_picture() {
    let mut bench = objects(0xA0);
    bench.object(0, [100, 250, 0, 0], 2);
    let shown = bench.show();
    // Line 0 of the search is the row 6 of the object, and it is seen in line 1.
    assert_ne!(shown.at(100, 0), 0);
    assert_ne!(shown.at(100, 57), 0);
    assert_eq!(shown.at(100, 58), 0);
}

#[test]
fn objects_can_be_partly_to_the_left_of_the_picture() {
    let mut bench = objects(0x20);
    bench.object(0, [244, 50, 0, 0], 3);
    let shown = bench.show();
    // From x = -12, the second tile has 4 pixels in the picture.
    let row = &shown.rows[50];
    assert_eq!(row[..4], [colour(1); 4]);
    assert_eq!(row[4..12], [colour(2); 8]);
    assert_eq!(row[12..20], [colour(3); 8]);
    assert_eq!(row[20], 0);
}

#[test]
fn interlaced_objects_show_every_other_row_in_each_field() {
    // For 8x8, and for 16x32, which is then only as high as 16x16.
    for (obsel, rows) in [(0x00, 8), (0xC0, 16)] {
        let mut bench = Bench::new();
        for tile in [0, 1, 16, 17, 32, 33] {
            bench.tile(tile * 16, 4, |_, y| (y + 1) as u8);
        }
        bench.set(0x01, obsel);
        bench.set(0x2C, 0x10);
        bench.set(0x33, 0x02);
        bench.object(0, [100, 50, 0, 0], 0);
        bench.set(0x00, 0x0F);
        for field in 0..2 {
            if field == 1 {
                bench.ppu.start_frame();
            }
            let shown = bench.finish();
            for line in 0..rows / 2 {
                let expected = 128 + (line * 2 + field) % 8 + 1;
                assert_eq!(usize::from(shown.at(100, 50 + line)), expected, "${obsel:02X}");
            }
            assert_eq!(shown.at(100, 50 + rows / 2), 0, "${obsel:02X}");
        }
    }
}

#[test]
fn lines_that_were_prepared_with_the_screen_off_have_no_objects() {
    let picture = |from: Beam, until: Beam| {
        let mut bench = objects(0xA0);
        bench.object(127, [100, 40, 0, 0], 2);
        bench.object(0, [10, 40, 0, 0], 2);
        bench.set(0x00, 0x0F);
        bench.ppu.write(0x00, 0x8F, from);
        bench.ppu.write(0x00, 0x0F, until);
        let shown = bench.finish();
        // The rows 59 to 62 of both objects.
        [10, 100].map(|x| (59..63).map(|y| shown.at(x, y) != 0).collect::<Vec<_>>())
    };
    // Line 60 is the row 59. Turned on again in its H-blank, the next line has no
    // objects, as the search for it was with the screen off.
    let found = picture(Beam::new(55, 1200), Beam::new(60, 1200));
    assert_eq!(found, [[false, false, true, true]; 2]);
    // Turned on in the middle of line 60, that line and the first object of the next are
    // missing. The search gets to the last object after that.
    let found = picture(Beam::new(55, 1200), Beam::new(60, 60));
    assert_eq!(found, [[false, false, true, true], [false, true, true, true]]);
}
