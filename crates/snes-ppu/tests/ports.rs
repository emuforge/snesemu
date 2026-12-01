//! The memory ports, the counters, the status registers, open bus, and lines and frames.

mod common;

use common::{Bench, START, rgb};
use snes_ppu::{Beam, Ppu, Region};

/// A moment in the picture, when VRAM cannot be used.
const DRAWING: Beam = Beam::new(50, 500);

fn read(ppu: &mut Ppu, reg: u8, at: Beam) -> u8 {
    ppu.read(reg, at, 0x77)
}

/// Both bytes of a register with two, or of two registers.
fn read_word(ppu: &mut Ppu, low: u8, high: u8, at: Beam) -> u16 {
    let low = read(ppu, low, at);
    u16::from_le_bytes([low, read(ppu, high, at)])
}

fn set_address(bench: &mut Bench, address: u16) {
    let [low, high] = address.to_le_bytes();
    bench.set(0x16, low);
    bench.set(0x17, high);
}

// VRAM.

#[test]
fn the_first_word_is_read_twice_after_the_address_is_set() {
    let mut bench = Bench::new();
    bench.vram(0x1000, &[0x1111, 0x2222, 0x3333]);
    set_address(&mut bench, 0x1000);
    let words = [0; 4].map(|_| read_word(&mut bench.ppu, 0x39, 0x3A, START));
    assert_eq!(words, [0x1111, 0x1111, 0x2222, 0x3333]);
}

#[test]
fn writing_leaves_the_prefetched_word_alone() {
    let mut bench = Bench::new();
    bench.vram(0x1000, &[0x1111, 0x2222]);
    set_address(&mut bench, 0x1000);
    bench.set(0x18, 0xAA);
    bench.set(0x19, 0xAA);
    assert_eq!(read_word(&mut bench.ppu, 0x39, 0x3A, START), 0x1111);
    assert_eq!(read_word(&mut bench.ppu, 0x39, 0x3A, START), 0x2222);
    assert_eq!(bench.ppu.vram()[0x1000], 0xAAAA);
}

#[test]
fn the_address_moves_after_the_chosen_byte_and_by_the_chosen_step() {
    for (mode, step) in [(0x00, 1), (0x01, 32), (0x02, 128), (0x03, 128)] {
        for after_high in [false, true] {
            let mut bench = Bench::new();
            bench.set(0x15, mode | u8::from(after_high) << 7);
            set_address(&mut bench, 0x2000);
            // Only one of these two moves the address.
            bench.set(if after_high { 0x18 } else { 0x19 }, 0x12);
            bench.set(if after_high { 0x19 } else { 0x18 }, 0x34);
            bench.set(0x18, 0x56);
            let first = if after_high { 0x3412 } else { 0x1234 };
            assert_eq!(bench.ppu.vram()[0x2000], first);
            assert_eq!(bench.ppu.vram()[0x2000 + step], 0x56);
        }
    }
}

#[test]
#[allow(clippy::unusual_byte_groupings, reason = "the groups are the parts that move")]
fn remapping_turns_the_low_bits_of_the_address_by_three() {
    // From fullsnes: aaaYYYxxxxxP and so on becomes aaaxxxxxPYYY.
    for (mode, address, word) in [
        (0x80, 0b0101_0110_1010_0110, 0b0101_0110_1010_0110),
        (0x84, 0b0101_0110_101_00110, 0b0101_0110_00110_101),
        (0x88, 0b0101_011_010_100110, 0b0101_011_100110_010),
        (0x8C, 0b0101_01_101_0100110, 0b0101_01_0100110_101),
    ] {
        let mut bench = Bench::new();
        bench.set(0x15, mode);
        set_address(&mut bench, address);
        bench.set(0x18, 0xCD);
        bench.set(0x19, 0xAB);
        assert_eq!(bench.ppu.vram()[word], 0xABCD, "VMAIN ${mode:02X}");
        // Reading uses it too, and the address itself is not changed.
        set_address(&mut bench, address);
        assert_eq!(read_word(&mut bench.ppu, 0x39, 0x3A, START), 0xABCD);
    }
}

#[test]
fn bit_15_of_the_address_is_not_connected() {
    let mut bench = Bench::new();
    bench.vram(0xFFFF, &[0x1234, 0x5678]);
    assert_eq!(bench.ppu.vram()[0x7FFF], 0x1234);
    assert_eq!(bench.ppu.vram()[0], 0x5678);
}

#[test]
fn writes_are_lost_while_the_picture_is_drawn_but_the_address_moves() {
    let mut bench = Bench::new();
    bench.vram(0x1000, &[0x1111, 0x2222]);
    set_address(&mut bench, 0x1000);
    bench.set(0x00, 0x0F);
    let ppu = &mut bench.ppu;
    ppu.write(0x18, 0xAA, DRAWING);
    ppu.write(0x19, 0xAA, DRAWING);
    // In V-blank, the next word is written.
    ppu.write(0x18, 0xBB, Beam::new(225, 0));
    ppu.write(0x19, 0xBB, Beam::new(225, 6));
    assert_eq!(ppu.vram()[0x1000..0x1002], [0x1111, 0xBBBB]);
}

#[test]
fn vram_can_be_used_in_forced_blank_and_v_blank_only() {
    let write = |inidisp: u8, setini: u8, at: Beam| {
        let mut bench = Bench::new();
        bench.vram(0x1000, &[0]);
        set_address(&mut bench, 0x1000);
        bench.set(0x33, setini);
        bench.set(0x00, inidisp);
        bench.ppu.write(0x18, 0xAA, at);
        bench.ppu.vram()[0x1000] == 0xAA
    };
    assert!(write(0x8F, 0, DRAWING));
    assert!(!write(0x0F, 0, DRAWING));
    assert!(!write(0x0F, 0, Beam::new(0, 1300)), "line 0");
    assert!(!write(0x0F, 0, Beam::new(50, 1300)), "H-blank");
    assert!(!write(0x0F, 0, Beam::new(224, 1363)));
    assert!(write(0x0F, 0, Beam::new(225, 0)));
    assert!(!write(0x0F, 4, Beam::new(239, 1363)));
    assert!(write(0x0F, 4, Beam::new(240, 0)));
}

#[test]
fn overscan_locks_vram_again_after_v_blank_has_begun() {
    let mut bench = Bench::new();
    bench.vram(0x1000, &[0, 0]);
    set_address(&mut bench, 0x1000);
    bench.set(0x00, 0x0F);
    let ppu = &mut bench.ppu;
    for (byte, setini) in [(0x11, 4), (0x22, 0), (0x33, 0)] {
        ppu.write(0x18, byte, Beam::new(230, 100));
        ppu.write(0x33, setini, Beam::new(230, 100));
    }
    // $22 was written with overscan on.
    assert_eq!(ppu.vram()[0x1000], 0x33);
    ppu.write(0x33, 4, Beam::new(231, 0));
    ppu.write(0x18, 0x44, Beam::new(231, 0));
    assert_eq!(ppu.vram()[0x1000], 0x33);
}

// CGRAM.

#[test]
fn a_colour_changes_with_its_second_byte() {
    let mut bench = Bench::new();
    bench.set(0x21, 5);
    bench.set(0x22, 0x34);
    assert_eq!(bench.ppu.cgram()[5], 5);
    bench.set(0x22, 0xFF);
    assert_eq!(bench.ppu.cgram()[5], 0x7F34);
    bench.set(0x22, 0x56);
    // A new address starts with the first byte again.
    bench.set(0x21, 6);
    bench.set_word(0x22, 0x1122);
    assert_eq!(bench.ppu.cgram()[6], 0x1122);
}

#[test]
fn reading_colours_has_open_bus_in_bit_15_and_shares_the_address() {
    let mut bench = Bench::new();
    bench.colour(7, 0x1280);
    bench.colour(8, 0x2345);
    bench.set(0x21, 7);
    // The first byte has bit 7 set, and leaves it on PPU2's bus.
    assert_eq!(read_word(&mut bench.ppu, 0x3B, 0x3B, START), 0x9280);
    assert_eq!(read(&mut bench.ppu, 0x3B, START), 0x45);
    bench.set(0x22, 0x6A);
    assert_eq!(bench.ppu.cgram()[8] >> 8, 0x6A);
}

// OAM.

#[test]
fn a_word_of_the_first_table_changes_with_its_second_byte() {
    // Super Famicom Development Wiki, "Sprites" has this sequence.
    let mut bench = Bench::new();
    bench.oam_address(0);
    for _ in 0..8 {
        bench.set(0x04, 0);
    }
    bench.oam_address(0);
    let oam = |ppu: &Ppu| ppu.oam()[..6].to_vec();
    bench.set(0x04, 1);
    read(&mut bench.ppu, 0x38, START);
    read(&mut bench.ppu, 0x38, START);
    bench.set(0x04, 2);
    read(&mut bench.ppu, 0x38, START);
    bench.set(0x04, 3);
    assert_eq!(oam(&bench.ppu), [0, 0, 1, 2, 1, 3]);
}

#[test]
fn bytes_of_the_second_table_change_at_once_and_it_is_repeated() {
    let mut bench = Bench::new();
    bench.oam_address(0x100);
    bench.set(0x04, 0x12);
    assert_eq!(bench.ppu.oam()[512], 0x12);
    bench.oam_address(0x1FF);
    bench.set(0x04, 0x34);
    bench.set(0x04, 0x56);
    assert_eq!(bench.ppu.oam()[542..], [0x34, 0x56]);
    // The address goes on at the first byte of all.
    assert_eq!(read(&mut bench.ppu, 0x38, START), bench.ppu.oam()[0]);
}

#[test]
fn writing_either_half_of_the_oam_address_loads_all_of_it() {
    let mut bench = Bench::new();
    bench.oam_address(0x104);
    for _ in 0..4 {
        bench.set(0x04, 0);
    }
    bench.set(0x03, 1);
    bench.set(0x04, 0x99);
    assert_eq!(bench.ppu.oam()[512 + 8], 0x99);
}

/// Sets the address to word 8, reads four bytes, and says whether it is back at 8 when
/// `at` comes.
fn reloads(inidisp: u8, setini: u8, at: Beam) -> bool {
    let mut bench = Bench::new();
    bench.oam_address(8);
    bench.set(0x04, 0xAB);
    bench.set(0x04, 0xCD);
    bench.oam_address(8);
    bench.set(0x33, setini);
    bench.set(0x00, inidisp);
    let ppu = &mut bench.ppu;
    for _ in 0..4 {
        read(ppu, 0x38, Beam::new(100, 100));
    }
    read(ppu, 0x38, at) == 0xAB
}

#[test]
fn v_blank_loads_the_oam_address_at_dot_10_unless_the_screen_is_off() {
    assert!(!reloads(0x0F, 0, Beam::new(225, 39)));
    assert!(reloads(0x0F, 0, Beam::new(225, 40)));
    assert!(reloads(0x0F, 0, Beam::new(250, 0)));
    assert!(!reloads(0x8F, 0, Beam::new(250, 0)));
    assert!(!reloads(0x0F, 4, Beam::new(240, 39)));
    assert!(reloads(0x0F, 4, Beam::new(240, 40)));
}

#[test]
fn turning_the_screen_on_loads_the_oam_address() {
    let mut bench = Bench::new();
    bench.oam_address(8);
    bench.set(0x04, 0xAB);
    bench.set(0x04, 0xCD);
    bench.set(0x00, 0x80);
    assert_eq!(read(&mut bench.ppu, 0x38, START), 0, "only a change does");
    bench.set(0x00, 0x0F);
    assert_eq!(read(&mut bench.ppu, 0x38, START), 0xAB);
}

// The multiplier.

#[test]
fn mpy_is_m7a_times_the_last_byte_of_m7b() {
    for (a, b) in [(0x1234, 0x12), (-0x1234, 0x7F), (0x7FFF, -0x80), (-0x8000, -0x80), (-1, -1)] {
        let mut bench = Bench::new();
        bench.set_word(0x1B, (a as i16) as u16);
        bench.set(0x1C, (b as i8) as u8);
        let bytes = [0x34, 0x35, 0x36].map(|reg| u32::from(read(&mut bench.ppu, reg, START)));
        let product = bytes[0] | bytes[1] << 8 | bytes[2] << 16;
        assert_eq!(product, ((a * b) as u32) & 0xFF_FFFF, "{a} times {b}");
    }
}

#[test]
fn mode_7_uses_the_multiplier_for_itself_while_it_draws() {
    let mut bench = Bench::new();
    let [a, b, c, d] = [0x0123, 0x0456, -0x0789, 0x0ABC];
    for (reg, value) in (0x1B..).zip([a, b, c, d]) {
        bench.set_word(reg, (value as i16) as u16);
    }
    bench.set_word(0x0D, 300);
    bench.set_word(0x0E, 200);
    bench.set_word(0x1F, 100);
    bench.set_word(0x20, 50);
    bench.set(0x1A, 0x01);
    bench.set(0x05, 7);
    bench.set(0x00, 0x0F);
    let mut product = |at: Beam| {
        let bytes = [0x34, 0x35, 0x36].map(|reg| u32::from(read(&mut bench.ppu, reg, at)));
        bytes[0] | bytes[1] << 8 | bytes[2] << 16
    };
    let eighth = |value: i32| ((value >> 3) as u32) & 0xFF_FFFF;
    // Each half dot, from column -3 to 0.5 (fullsnes). Column 0 is at clock 88 here. The
    // line is 40, and the picture is flipped from left to right.
    let expected = [a * 200, d * 150, b * 150, c * 200, b * 40, d * 40, a * 255, c * 255, a * 254];
    for (clock, value) in (76..).step_by(2).zip(expected) {
        assert_eq!(product(Beam::new(40, clock)), eighth(value), "clock {clock}");
    }
    assert_eq!(product(Beam::new(225, 0)), ((a * (b >> 8)) as u32) & 0xFF_FFFF);
}

// Counters and status.

#[test]
fn the_counters_are_read_in_two_bytes_with_open_bus() {
    let mut bench = Bench::new();
    let at = Beam::new(0x101, 600);
    let ppu = &mut bench.ppu;
    assert_eq!(read(ppu, 0x37, at), 0x77, "SLHV is the CPU's open bus");
    assert_eq!(read(ppu, 0x3F, at) & 0x40, 0x40);
    assert_eq!(read(ppu, 0x3F, at) & 0x40, 0, "reading clears the flag");
    assert_eq!(read(ppu, 0x3C, at), 150);
    // Bit 8 of 150 is 0. The rest is from the byte before.
    assert_eq!(read(ppu, 0x3C, at), 150 & 0xFE);
    assert_eq!(read(ppu, 0x3D, at), 0x01);
    assert_eq!(read(ppu, 0x3D, at), 0x01);
    // STAT78 makes both start with the first byte again. A latch does not.
    read(ppu, 0x3D, at);
    read(ppu, 0x37, Beam::new(0x101, 604));
    assert_eq!(read(ppu, 0x3D, at) & 1, 1);
    read(ppu, 0x3C, at);
    read(ppu, 0x3F, at);
    assert_eq!(read(ppu, 0x3C, at), 151);
}

#[test]
fn the_latch_pin_latches_when_it_goes_low_and_stops_slhv() {
    let mut ppu = Ppu::new(Region::Ntsc);
    let latched = |ppu: &mut Ppu| {
        read(ppu, 0x3F, Beam::new(200, 0));
        read_word(ppu, 0x3C, 0x3C, Beam::new(200, 0)) & 0x1FF
    };
    assert_eq!(latched(&mut ppu), 0x1FF, "at power-on");
    ppu.set_latch_pin(false, Beam::new(100, 400));
    assert_eq!(read(&mut ppu, 0x3F, Beam::new(100, 400)) & 0x40, 0x40);
    assert_eq!(read(&mut ppu, 0x3F, Beam::new(100, 400)) & 0x40, 0x40, "not cleared while low");
    read(&mut ppu, 0x37, Beam::new(100, 800));
    assert_eq!(latched(&mut ppu), 100);
    ppu.set_latch_pin(true, Beam::new(200, 800));
    assert_eq!(latched(&mut ppu), 100);
    assert_eq!(read(&mut ppu, 0x3F, Beam::new(200, 800)) & 0x40, 0);
    read(&mut ppu, 0x37, Beam::new(200, 800));
    assert_eq!(latched(&mut ppu), 200);
}

#[test]
fn stat77_and_stat78_have_the_version_region_field_and_open_bus() {
    let at = Beam::new(10, 0);
    let mut ppu = Ppu::new(Region::Ntsc);
    assert_eq!(read(&mut ppu, 0x3E, at), 0x01);
    assert_eq!(read(&mut ppu, 0x3F, at), 0x03);
    assert_eq!(read(&mut Ppu::new(Region::Pal), 0x3F, at), 0x13);

    let mut bench = Bench::new();
    bench.colour(0, 0x0030);
    bench.vram(0, &[0x0010]);
    set_address(&mut bench, 0);
    bench.set(0x21, 0);
    let ppu = &mut bench.ppu;
    read(ppu, 0x39, START);
    read(ppu, 0x3B, START);
    assert_eq!(read(ppu, 0x3E, START), 0x11);
    assert_eq!(read(ppu, 0x3F, START), 0x23);

    ppu.start_frame();
    assert_eq!(read(ppu, 0x3F, Beam::new(0, 3)) & 0x80, 0, "the field changes at dot 1");
    assert_eq!(read(ppu, 0x3F, Beam::new(0, 4)) & 0x80, 0x80);
}

#[test]
fn write_only_registers_of_ppu1_have_its_open_bus() {
    let mut bench = Bench::new();
    bench.vram(0, &[0x00A5]);
    set_address(&mut bench, 0);
    assert_eq!(read(&mut bench.ppu, 0x39, START), 0xA5);
    for reg in 0x00..0x30 {
        let ppu1 = matches!(reg & 15, 4 | 5 | 6 | 8 | 9 | 10);
        let expected = if ppu1 { 0xA5 } else { 0x77 };
        assert_eq!(read(&mut bench.ppu, reg, START), expected, "$21{reg:02X}");
    }
    for reg in 0x30..0x34 {
        assert_eq!(read(&mut bench.ppu, reg, START), 0x77, "$21{reg:02X}");
    }
}

// Lines and frames.

#[test]
fn lines_and_frames_have_their_lengths() {
    // Region, interlace, and for both fields: lines, and the length of lines 240 and 311.
    let cases = [
        (Region::Ntsc, 0, [(262, 1364, 1364), (262, 1360, 1364)]),
        (Region::Ntsc, 1, [(263, 1364, 1364), (262, 1364, 1364)]),
        (Region::Pal, 0, [(312, 1364, 1364), (312, 1364, 1364)]),
        (Region::Pal, 1, [(313, 1364, 1364), (312, 1364, 1368)]),
    ];
    for (region, interlace, fields) in cases {
        let mut ppu = Ppu::new(region);
        ppu.write(0x33, interlace, START);
        for expected in fields {
            let found = (ppu.frame_lines(), ppu.line_clocks(240), ppu.line_clocks(311));
            assert_eq!(found, expected, "{region:?}, interlace {interlace}");
            assert_eq!(ppu.line_clocks(0), 1364);
            ppu.start_frame();
        }
    }
}

#[test]
fn the_picture_has_224_or_239_lines_and_each_begins_at_line_1() {
    for (setini, height) in [(0, 224), (4, 239)] {
        let mut bench = Bench::new();
        bench.set(0x33, setini);
        bench.set(0x00, 0x0F);
        assert_eq!(usize::from(bench.ppu.vblank_line()), height + 1);
        // White in line 1 and in the last line.
        for (line, colour) in [(0, 0x7FFF), (1, 0), (height as u16 - 1, 0x7FFF)] {
            let at = Beam::new(line, 1200);
            bench.ppu.write(0x21, 0, at);
            bench.ppu.write(0x22, colour as u8, at);
            bench.ppu.write(0x22, (colour >> 8) as u8, at);
        }
        let shown = bench.finish();
        assert_eq!((shown.rows.len(), shown.rows[0].len()), (height, 256));
        for (y, row) in shown.rows.iter().enumerate() {
            let white = y == 0 || y == height - 1;
            let expected = if white { rgb(31, 31, 31) } else { 0 };
            assert!(row.iter().all(|&colour| colour == expected), "row {y}");
        }
    }
}

#[test]
fn v_blank_that_comes_late_ends_the_picture_there() {
    let mut bench = Bench::new();
    bench.colour(0, 0x7FFF);
    bench.set(0x33, 4);
    bench.set(0x00, 0x0F);
    // Overscan is turned off in line 229, so V-blank begins with line 230.
    bench.ppu.write(0x33, 0, Beam::new(229, 1300));
    bench.ppu.catch_up(Beam::new(230, 0));
    let shown = common::Shown::of(&bench.ppu);
    assert_eq!(shown.rows.len(), 239);
    assert_eq!((shown.at(0, 228), shown.at(0, 229)), (0x7FFF, 0));
}

#[test]
fn turning_overscan_on_in_v_blank_does_not_end_it() {
    let mut bench = Bench::new();
    bench.colour(0, 0x7FFF);
    let first = bench.show();
    bench.ppu.write(0x33, 4, Beam::new(226, 0));
    bench.ppu.catch_up(Beam::new(261, 0));
    assert_eq!(common::Shown::of(&bench.ppu), first);
}

#[test]
fn reset_turns_the_screen_off_and_keeps_the_memories() {
    let mut bench = Bench::new();
    bench.vram(5, &[0x1234]);
    bench.set(0x33, 5);
    bench.show();
    bench.ppu.start_frame();
    bench.ppu.reset();
    let ppu = &bench.ppu;
    assert!(ppu.forced_blank() && !ppu.interlace() && !ppu.is_overscan());
    assert_eq!((ppu.field(), ppu.vram()[5], ppu.cgram()[9]), (0, 0x1234, 9));
}

#[test]
fn the_first_frame_after_power_on_and_reset_has_field_0_from_its_start() {
    let mut ppu = Ppu::new(Region::Ntsc);
    assert_eq!(read(&mut ppu, 0x3F, START) & 0x80, 0);
    ppu.start_frame();
    ppu.reset();
    assert_eq!(read(&mut ppu, 0x3F, START) & 0x80, 0);
    // After two frames, the field is 0 again, and was 1 before.
    ppu.start_frame();
    ppu.start_frame();
    assert_eq!(read(&mut ppu, 0x3F, START) & 0x80, 0x80);
    assert_eq!(read(&mut ppu, 0x3F, Beam::new(0, 4)) & 0x80, 0);
}
